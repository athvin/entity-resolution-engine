//! Session-authenticated planning and confirmation for the dashboard.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use er_reconcile::assertions::Assertion;
use serde::Deserialize;
use serde_json::json;

use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::{self, Refusal};
use crate::{
    AppState, Principal, Role, UnmergeApplied, UnmergePreview, active_to_assertions, connect_pg,
    dataset_or_404, detail_err, guard, org_or_404, pg, plan_unmerge_on_dataset,
    refuse_unless_active_dataset, stage_separation, validate_unmerge_records,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/split/preview",
            post(preview),
        )
        .route(
            "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/split/confirm",
            post(confirm),
        )
}

#[derive(Deserialize)]
pub(super) struct SplitSelection {
    pub(super) records: Vec<String>,
}

pub(super) struct StewardRefusal(pub(super) Box<Response>);

impl IntoResponse for StewardRefusal {
    fn into_response(self) -> Response {
        *self.0
    }
}

impl From<Refusal> for StewardRefusal {
    fn from(refusal: Refusal) -> Self {
        Self(Box::new(refusal.into_response()))
    }
}

pub(super) async fn steward(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
) -> Result<Principal, StewardRefusal> {
    let hash = web_session::token_hash(headers)?;
    let identity = web_session::read_identity(state, &hash).await?;
    let principal = identity.tenant_principal(org, headers)?;
    guard(&principal, org, Role::Steward)
        .map_err(|refusal| StewardRefusal(Box::new(refusal.into_response())))?;
    Ok(principal)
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

/// Steward: preview an entity split.
async fn preview(
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(body): Json<SplitSelection>,
) -> Result<Json<UnmergePreview>, StewardRefusal> {
    steward(&state, &headers, &org).await?;
    let plan = preview_entity_split(&state, (&org, &ds), entity_id, body.records).await?;
    Ok(Json::<UnmergePreview>(plan))
}

pub(super) async fn preview_entity_split(
    state: &AppState,
    (org, ds): (&str, &str),
    entity_id: String,
    records: Vec<String>,
) -> Result<UnmergePreview, StewardRefusal> {
    validate_unmerge_records(&records).map_err(StewardRefusal)?;
    let client = connect_pg(pg_dsn(state)?).await.map_err(StewardRefusal)?;
    let org_row = org_or_404(&client, org).await.map_err(StewardRefusal)?;
    let dataset = dataset_or_404(&client, &org_row, ds)
        .await
        .map_err(StewardRefusal)?;
    refuse_unless_active_dataset(&org_row, &dataset, "entity splits").map_err(StewardRefusal)?;
    let pending = pending_assertions(&client, &dataset.id).await?;
    let plan = plan_unmerge_on_dataset(dataset, entity_id, records, pending)
        .await
        .map_err(StewardRefusal)?;
    Ok(plan.preview)
}

/// Steward: confirm an entity split preview.
async fn confirm(
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(expected): Json<UnmergePreview>,
) -> Result<Json<UnmergeApplied>, StewardRefusal> {
    let principal = steward(&state, &headers, &org).await?;
    let receipt =
        confirm_entity_split(&state, &principal, (&org, &ds), entity_id, expected, None).await?;
    Ok(Json::<UnmergeApplied>(receipt))
}

pub(super) async fn confirm_entity_split(
    state: &AppState,
    principal: &Principal,
    (org, ds): (&str, &str),
    entity_id: String,
    expected: UnmergePreview,
    staff_audit: Option<&ImpersonatedMutation>,
) -> Result<UnmergeApplied, StewardRefusal> {
    validate_unmerge_records(&expected.records).map_err(StewardRefusal)?;
    if expected.version.as_ref().is_some_and(|version| {
        version.len() != 64 || !version.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) {
        return Err(refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a split preview is required",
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
    let dataset_id = dataset.id.clone();
    let key = split_key(&dataset_id, &entity_id, &expected);
    // A retry of a versioned preview can recover its receipt after the worker
    // has moved the selected records to a different entity.
    if expected.version.is_some()
        && let Some(receipt) = prior_receipt(&tx, &org_row.id, &key).await?
    {
        return Ok(receipt);
    }
    refuse_unless_active_dataset(&org_row, &dataset, "entity splits").map_err(StewardRefusal)?;
    if locked.state != "active" {
        return Err(refusal(
            StatusCode::CONFLICT,
            "this dataset is no longer active",
        ));
    }

    let pending = pending_assertions(&tx, &dataset_id).await?;
    let plan = plan_unmerge_on_dataset(
        dataset,
        entity_id.clone(),
        expected.records.clone(),
        pending,
    )
    .await
    .map_err(StewardRefusal)?;
    // Accept a preview fetched before the version field was released, provided
    // all the details presented to the steward agree with the current plan.
    if expected.records != plan.preview.records
        || expected.representative != plan.preview.representative
        || expected.remaining != plan.preview.remaining
        || expected
            .version
            .as_ref()
            .is_some_and(|version| Some(version) != plan.preview.version.as_ref())
    {
        return Err(refusal(
            StatusCode::CONFLICT,
            "the entity changed while you reviewed the split. Review the refreshed preview.",
        ));
    }
    let key = split_key(&dataset_id, &entity_id, &plan.preview);
    if expected.version.is_none()
        && let Some(receipt) = prior_receipt(&tx, &org_row.id, &key).await?
    {
        return Ok(receipt);
    }
    let action_ids = stage_separation(
        &tx,
        principal,
        (&org_row.id, org, &dataset_id),
        &format!("unmerge:{entity_id}"),
        &plan.pairs,
    )
    .await?;
    let params = json!({ "skip_ingest": true, "split_actions": action_ids });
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
    Ok(receipt(action_ids, job.id))
}

fn split_key(dataset_id: &str, entity_id: &str, preview: &UnmergePreview) -> String {
    format!(
        "entity-split:{}",
        pg::hash_secret(&json!([dataset_id, entity_id, preview]).to_string()),
    )
}

async fn prior_receipt(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    key: &str,
) -> Result<Option<UnmergeApplied>, StewardRefusal> {
    let Some(job) = er_entities::job::read::by_idempotency_key(client, org_id, key)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    let action_ids = serde_json::from_value(job.params["split_actions"].clone()).map_err(|_| {
        refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            "split receipt is unavailable",
        )
    })?;
    Ok(Some(receipt(action_ids, job.id)))
}

fn receipt(action_ids: Vec<String>, job_id: String) -> UnmergeApplied {
    UnmergeApplied {
        status: "applied",
        pairs: action_ids.len(),
        action_ids,
        apply_job: job_id,
    }
}
pub(super) async fn pending_assertions(
    client: &impl tokio_postgres::GenericClient,
    dataset_id: &str,
) -> Result<Vec<Assertion>, tokio_postgres::Error> {
    let pending = er_entities::staged_steward_action::read::pending(client, dataset_id).await?;
    let rows = pending
        .into_iter()
        .filter_map(|row| {
            let action = &row.action;
            (action.get("type")?.as_str()? == "add_assertion").then_some(())?;
            Some((
                row.id,
                action.get("a")?.as_str()?.to_owned(),
                action.get("b")?.as_str()?.to_owned(),
                action.get("kind")?.as_str()?.to_owned(),
            ))
        })
        .collect();
    Ok(active_to_assertions(rows))
}
