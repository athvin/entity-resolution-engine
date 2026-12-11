//! Plan and confirm an entity merge through the dashboard session.
use std::collections::BTreeSet;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Json, Router, routing::post};
use er_reconcile::assertions::{Assertion, AssertionKind, check_contradiction_1};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::read::{self, GoldenRow};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_unmerge::{StewardRefusal, pending_assertions, steward};
use crate::{
    AppState, Principal, StagedApplied, active_to_assertions, canon_pair, connect_pg,
    dataset_or_404, detail_err, org_or_404, pg, pg_err, refuse_unless_active_dataset,
    with_dataset_lake,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/merge/preview",
            post(preview),
        )
        .route(
            "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/merge/confirm",
            post(confirm),
        )
}

#[derive(Deserialize)]
pub(super) struct MergeSelection {
    pub(super) target_id: String,
}

#[derive(Deserialize)]
pub(super) struct MergeConfirmation {
    target_id: String,
    version: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(super) struct MergePreview {
    version: String,
    source: GoldenRow,
    target: GoldenRow,
    source_members: Vec<String>,
    target_count: usize,
    pair: (String, String),
}

impl From<tokio_postgres::Error> for StewardRefusal {
    fn from(error: tokio_postgres::Error) -> Self {
        Self(Box::new(pg_err(error)))
    }
}

fn refusal(code: StatusCode, message: impl Into<String>) -> StewardRefusal {
    StewardRefusal(Box::new(detail_err(code, message)))
}

fn pg_dsn(state: &AppState) -> Result<&str, StewardRefusal> {
    state.dsn.as_deref().ok_or_else(|| {
        refusal(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        )
    })
}

fn entity_pair(source: &str, target: &str) -> Result<(), StewardRefusal> {
    if source.is_empty() || target.is_empty() || source == target {
        return Err(refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "choose two different entities to merge",
        ));
    }
    Ok(())
}

/// Steward: preview an entity merge.
async fn preview(
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(body): Json<MergeSelection>,
) -> Result<Json<MergePreview>, StewardRefusal> {
    steward(&state, &headers, &org).await?;
    let preview = preview_entity_merge(&state, &org, &ds, entity_id, body.target_id).await?;
    Ok(Json::<MergePreview>(preview))
}

pub(super) async fn preview_entity_merge(
    state: &AppState,
    org: &str,
    ds: &str,
    entity_id: String,
    target_id: String,
) -> Result<MergePreview, StewardRefusal> {
    entity_pair(&entity_id, &target_id)?;
    let client = connect_pg(pg_dsn(state)?).await.map_err(StewardRefusal)?;
    let org_row = org_or_404(&client, org).await.map_err(StewardRefusal)?;
    let dataset = dataset_or_404(&client, &org_row, ds)
        .await
        .map_err(StewardRefusal)?;
    refuse_unless_active_dataset(&org_row, &dataset, "entity merges").map_err(StewardRefusal)?;
    let pending = pending_assertions(&client, &dataset.id).await?;
    plan(dataset, entity_id, target_id, None, pending).await
}

/// Steward: confirm an entity merge preview.
async fn confirm(
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(body): Json<MergeConfirmation>,
) -> Result<(StatusCode, Json<StagedApplied>), StewardRefusal> {
    let principal = steward(&state, &headers, &org).await?;
    let staged =
        confirm_entity_merge(&state, &principal, (&org, &ds), entity_id, body, None).await?;
    Ok((StatusCode::CREATED, Json::<StagedApplied>(staged)))
}

pub(super) async fn confirm_entity_merge(
    state: &AppState,
    principal: &Principal,
    (org, ds): (&str, &str),
    entity_id: String,
    body: MergeConfirmation,
    staff_audit: Option<&ImpersonatedMutation>,
) -> Result<StagedApplied, StewardRefusal> {
    entity_pair(&entity_id, &body.target_id)?;
    if body.version.len() != 64 || !body.version.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a merge preview is required",
        ));
    }
    let mut client = connect_pg(pg_dsn(state)?).await.map_err(StewardRefusal)?;
    let org_row = org_or_404(&client, org).await.map_err(StewardRefusal)?;
    let dataset = dataset_or_404(&client, &org_row, ds)
        .await
        .map_err(StewardRefusal)?;
    let tx = client.transaction().await?;
    let locked = er_entities::dataset::read::lock_for_source_draft(&tx, &dataset.id)
        .await?
        .into_iter()
        .find(|row| row.org_id == org_row.id && row.state != "purging")
        .ok_or_else(|| refusal(StatusCode::NOT_FOUND, "dataset not found"))?;
    refuse_unless_active_dataset(&org_row, &dataset, "entity merges").map_err(StewardRefusal)?;
    if locked.state != "active" {
        return Err(refusal(
            StatusCode::CONFLICT,
            "this dataset is no longer active",
        ));
    }

    let ids = canon_pair(&entity_id, &body.target_id);
    let key = format!(
        "entity-merge:{}",
        pg::hash_secret(&json!([dataset.id, ids, body.version]).to_string())
    );
    // Under the dataset row lock a repeated command can recover its receipt
    // before it reads a newer lake snapshot or stages another action.
    if let Some(job) = er_entities::job::read::by_idempotency_key(&tx, &org_row.id, &key)
        .await?
        .into_iter()
        .next()
    {
        let action_id = job
            .params
            .get("merge_action")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                refusal(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "merge receipt is unavailable",
                )
            })?;
        return Ok(receipt(action_id.to_owned(), job.id));
    }
    let dataset_id = dataset.id.clone();
    let pending = pending_assertions(&tx, &dataset_id).await?;
    let target_id = body.target_id;
    let merge = plan(
        dataset,
        entity_id.clone(),
        target_id.clone(),
        Some(body.version),
        pending,
    )
    .await?;
    let (a, b) = merge.pair;
    let action = json!({
        "type": "add_assertion",
        "kind": "always",
        "a": a,
        "b": b,
        "created_by": principal.actor,
        "note": "ad-hoc merge from records",
    });
    let action_id = pg::stage_action(
        &tx,
        &org_row.id,
        Some(&dataset_id),
        &action,
        &principal.actor,
    )
    .await?;
    pg::audit(
        &tx,
        &principal.actor,
        Some(org),
        Some(ds),
        "steward.add_assertion",
        &json!({ "action_id": action_id, "status": "staged", "source_entity": entity_id, "target_entity": target_id }),
    )
    .await?;
    let params = json!({ "skip_ingest": true, "merge_action": action_id });
    let job = pg::enqueue(
        &tx,
        &org_row.id,
        Some(&dataset_id),
        "apply_corrections",
        0,
        Some(&key),
        Some(&params),
        principal.provenance(),
    )
    .await?;
    if let Some(audit) = staff_audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if staff_audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(receipt(action_id, job.id))
}

fn receipt(action_id: String, apply_job: String) -> StagedApplied {
    StagedApplied {
        status: "staged",
        action_id,
        pending_until_next_reconcile: false,
        apply_job,
    }
}

async fn plan(
    dataset: pg::DatasetDetail,
    source_id: String,
    target_id: String,
    expected: Option<String>,
    pending: Vec<Assertion>,
) -> Result<MergePreview, StewardRefusal> {
    with_dataset_lake(dataset, move |session, dataset| {
        let lake_error = |detail| {
            refusal(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake read: {detail}"),
            )
        };
        let snapshot = read::latest_snapshot(session).map_err(lake_error)?;
        let ids = canon_pair(&source_id, &target_id);
        let version = pg::hash_secret(&json!([dataset.id, ids, snapshot]).to_string());
        if expected.is_some_and(|value| value != version) {
            return Err(refusal(
                StatusCode::CONFLICT,
                "the entities changed while you reviewed the merge. Review the refreshed preview.",
            ));
        }
        let source_members =
            read::entity_member_keys(session, snapshot, &source_id).map_err(lake_error)?;
        let target_members =
            read::entity_member_keys(session, snapshot, &target_id).map_err(lake_error)?;
        let (Some(source_anchor), Some(target_anchor)) =
            (source_members.first(), target_members.first())
        else {
            return Err(refusal(
                StatusCode::NOT_FOUND,
                "one of the entities has no current records",
            ));
        };
        let pair = canon_pair(source_anchor, target_anchor);
        let mut assertions =
            active_to_assertions(read::active_assertions(session, snapshot).map_err(lake_error)?);
        assertions.extend(pending);
        check_merge(&source_members, &target_members, &pair, assertions)?;
        let entity_type = if dataset.entity_type == "account" {
            er_config::EntityType::Account
        } else {
            er_config::EntityType::Person
        };
        let golden = |id| {
            read::golden_by_id(session, entity_type, snapshot, id)
                .map_err(lake_error)?
                .ok_or_else(|| {
                    refusal(
                        StatusCode::NOT_FOUND,
                        "one of the entities is no longer current",
                    )
                })
        };
        let source = golden(&source_id)?;
        let target = golden(&target_id)?;
        Ok(MergePreview {
            version,
            source,
            target,
            source_members,
            target_count: target_members.len(),
            pair,
        })
    })
    .await
    .map_err(StewardRefusal)?
}

fn check_merge(
    source: &[String],
    target: &[String],
    pair: &(String, String),
    mut assertions: Vec<Assertion>,
) -> Result<(), StewardRefusal> {
    let source: BTreeSet<&str> = source.iter().map(String::as_str).collect();
    let target: BTreeSet<&str> = target.iter().map(String::as_str).collect();
    let crosses_entities = |a: &str, b: &str| {
        (source.contains(a) && target.contains(b)) || (source.contains(b) && target.contains(a))
    };
    if assertions.iter().any(|rule| {
        rule.active
            && rule.kind == AssertionKind::Never
            && crosses_entities(&rule.rec_a_key, &rule.rec_b_key)
    }) {
        return Err(refusal(
            StatusCode::CONFLICT,
            "a never-match rule keeps these entities apart",
        ));
    }
    if assertions.iter().any(|rule| {
        rule.active
            && rule.kind == AssertionKind::Always
            && crosses_entities(&rule.rec_a_key, &rule.rec_b_key)
    }) {
        return Err(refusal(
            StatusCode::CONFLICT,
            "an always-match rule already joins these entities",
        ));
    }
    // A pair outside the current membership can still conflict through the
    // closure of existing always-rules. Ignore unrelated contradictions.
    const PROPOSED: &str = "preview-entity-merge";
    assertions.push(Assertion {
        assertion_id: PROPOSED.to_owned(),
        rec_a_key: pair.0.clone(),
        rec_b_key: pair.1.clone(),
        kind: AssertionKind::Always,
        active: true,
    });
    if check_contradiction_1(&assertions).iter().any(|conflict| {
        conflict
            .always_assertion_ids
            .iter()
            .any(|id| id == PROPOSED)
    }) {
        return Err(refusal(
            StatusCode::CONFLICT,
            "this merge conflicts with existing match rules",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;

    fn rule(id: &str, kind: AssertionKind, a: &str, b: &str) -> Assertion {
        Assertion {
            assertion_id: id.to_owned(),
            rec_a_key: a.to_owned(),
            rec_b_key: b.to_owned(),
            kind,
            active: true,
        }
    }

    #[test]
    fn checks_all_current_members_and_the_transitive_always_rules() {
        use AssertionKind::{Always, Never};
        let source = ["a".to_owned(), "a2".to_owned()];
        let target = ["b".to_owned(), "b2".to_owned()];
        let pair = ("a".to_owned(), "b".to_owned());

        let non_representative = vec![rule("1", Never, "a2", "b2")];
        let transitive = vec![
            rule("2", Always, "a", "c"),
            rule("3", Always, "b", "d"),
            rule("4", Never, "c", "d"),
        ];
        for assertions in [non_representative, transitive] {
            let error = check_merge(&source, &target, &pair, assertions).unwrap_err();
            assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
        }

        let unrelated = vec![rule("5", Always, "x", "y"), rule("6", Never, "x", "y")];
        assert!(check_merge(&source, &target, &pair, unrelated).is_ok());
    }
}
