//! Preview and confirm the entities a steward selected on the Records page.

use axum::body::Bytes;
use axum::extract::{
    Extension, Path, State,
    rejection::{BytesRejection, JsonRejection},
};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::{Json, Router, routing::post};
use er_reconcile::assertions::{Assertion, AssertionKind, check_contradiction_1};
use serde::Deserialize;
use serde_json::json;

use super::record_corrections::{correction_response, parse};
use super::{Workspace, dataset_access, not_found, require_same_origin};
use crate::manual_merge_selection::{Plan, Preview, Selection, at_snapshot, validate};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::web_unmerge::pending_assertions;
use crate::{
    AppState, MergeGroupIn, Principal, RecordCorrectionOrigin, Role, StagedBatchApplied,
    active_to_assertions, connect_pg, dataset_or_404, insert_merge_group_actions,
    merge_group_action, org_or_404, pg, read, refuse_unless_active_dataset, with_dataset_lake,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/orgs/{org}/datasets/{ds}/merges", post(raw_merge))
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/results/manual-merge/preview",
            post(preview),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/results/manual-merge/confirm",
            post(confirm),
        )
}

#[derive(Deserialize)]
struct Confirmation {
    #[serde(flatten)]
    selection: Selection,
    version: String,
}

async fn authorize(
    state: &AppState,
    web: &Workspace,
    dataset: &(String, String),
    headers: &HeaderMap,
) -> Result<(crate::web_session::BrowserIdentity, Principal), Refusal> {
    require_same_origin(web, headers)?;
    let (identity, principal) = dataset_access(state, dataset, headers).await?;
    crate::guard(&principal, &dataset.0, Role::Steward).map_err(|_| {
        Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "a steward role is required".into(),
        )
    })?;
    Ok((identity, principal))
}

fn input_error(_: JsonRejection) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        "send a valid manual merge request".into(),
    )
}

fn refused(status: StatusCode) -> Refusal {
    match status {
        StatusCode::NOT_FOUND => not_found(),
        StatusCode::CONFLICT => Refusal(
            status,
            "dataset_not_active",
            "the dataset is not active".into(),
        ),
        StatusCode::SERVICE_UNAVAILABLE => lake_error(),
        _ => Refusal(
            StatusCode::BAD_GATEWAY,
            "internal",
            "could not prepare the manual merge".into(),
        ),
    }
}

fn stale() -> Refusal {
    Refusal(
        StatusCode::CONFLICT,
        "conflict",
        "the selected entities changed while you reviewed the merge".into(),
    )
}

fn lake_error() -> Refusal {
    Refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "lake_unavailable",
        "could not read the selected members".into(),
    )
}

async fn load_dataset(
    state: &AppState,
    (org, ds): (&str, &str),
) -> Result<(tokio_postgres::Client, pg::OrgDetail, pg::DatasetDetail), Refusal> {
    let dsn = state.dsn.as_deref().ok_or_else(lake_error)?;
    let client = connect_pg(dsn)
        .await
        .map_err(|issue| refused(issue.status()))?;
    let tenant = org_or_404(&client, org)
        .await
        .map_err(|issue| refused(issue.status()))?;
    let dataset = dataset_or_404(&client, &tenant, ds)
        .await
        .map_err(|issue| refused(issue.status()))?;
    Ok((client, tenant, dataset))
}

async fn raw_merge(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(scope): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let (identity, principal) = authorize(&state, &web, &scope, &headers).await?;
    let body = parse::<MergeGroupIn>(body, "invalid merge bundle")?;
    if body.overrides.len() > 11
        || body.review_id.as_ref().is_some_and(String::is_empty)
        || body
            .overrides
            .iter()
            .any(|override_value| !override_value.clear && override_value.value.is_none())
    {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "invalid merge bundle".into(),
        ));
    }
    let (org, ds) = &scope;
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        org,
        Method::POST,
        format!("/v1/orgs/{org}/datasets/{ds}/merges"),
        &headers,
    );
    let response = merge_group_action(
        principal,
        state,
        scope,
        body,
        RecordCorrectionOrigin::Browser(audit.as_ref()),
    )
    .await;
    correction_response(response).await
}

async fn preview(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(scope): Path<(String, String)>,
    headers: HeaderMap,
    selection: Result<Json<Selection>, JsonRejection>,
) -> Result<Json<Preview>, Refusal> {
    authorize(&state, &web, &scope, &headers).await?;
    let Json(selection) = selection.map_err(input_error)?;
    validate(&selection)?;
    let (client, tenant, dataset) = load_dataset(&state, (&scope.0, &scope.1)).await?;
    refuse_unless_active_dataset(&tenant, &dataset, "manual merges")
        .map_err(|issue| refused(issue.status()))?;
    let pending = pending_assertions(&client, &dataset.id).await?;
    let planned = review(dataset, selection, pending).await?;
    Ok(Json(planned.preview))
}

async fn confirm(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(scope): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<Confirmation>, JsonRejection>,
) -> Result<Json<StagedBatchApplied>, Refusal> {
    let (identity, principal) = authorize(&state, &web, &scope, &headers).await?;
    let Json(input) = input.map_err(input_error)?;
    validate(&input.selection)?;
    if input.version.len() != 64 || !input.version.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "a manual merge preview is required".into(),
        ));
    }
    let (org, ds) = scope;
    let (mut client, tenant, dataset) = load_dataset(&state, (&org, &ds)).await?;
    let tx = client.transaction().await?;
    let locked = er_entities::dataset::read::lock_for_source_draft(&tx, &dataset.id)
        .await?
        .into_iter()
        .find(|row| row.org_id == tenant.id && row.state != "purging")
        .ok_or_else(not_found)?;
    let key = format!(
        "manual-merge:{}",
        pg::hash_secret(
            &json!([
                dataset.id,
                input.selection.entities,
                input.selection.survivor,
                input.version
            ])
            .to_string()
        )
    );
    if let Some(job) = er_entities::job::read::by_idempotency_key(&tx, &tenant.id, &key)
        .await?
        .into_iter()
        .next()
    {
        let action_ids = serde_json::from_value(job.params["manual_merge_actions"].clone())
            .map_err(|_| {
                Refusal(
                    StatusCode::BAD_GATEWAY,
                    "internal",
                    "the saved manual merge receipt is unavailable".into(),
                )
            })?;
        return Ok(Json(receipt(action_ids, job.id)));
    }
    refuse_unless_active_dataset(&tenant, &dataset, "manual merges")
        .map_err(|issue| refused(issue.status()))?;
    if locked.state != "active" {
        return Err(refused(StatusCode::CONFLICT));
    }
    let dataset_id = dataset.id.clone();
    let pending = pending_assertions(&tx, &dataset_id).await?;
    let planned = review(dataset, input.selection, pending)
        .await
        .map_err(|issue| {
            if issue.0 == StatusCode::NOT_FOUND {
                stale()
            } else {
                issue
            }
        })?;
    if planned.preview.version != input.version {
        return Err(stale());
    }
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        &org,
        Method::POST,
        format!("/v1/orgs/{org}/datasets/{ds}/merges"),
        &headers,
    );
    let result = stage_merge(
        &tx,
        &principal,
        (&tenant.id, &org, &dataset_id),
        planned,
        &key,
    )
    .await?;
    if let Some(audit) = &audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(Json(result))
}

async fn review(
    dataset: pg::DatasetDetail,
    selection: Selection,
    mut rules: Vec<Assertion>,
) -> Result<Plan, Refusal> {
    with_dataset_lake(dataset, move |session, dataset| {
        let snapshot = read::latest_snapshot(session).map_err(|_| lake_error())?;
        let protected =
            read::active_overlay_keys(session, snapshot, "protect").map_err(|_| lake_error())?;
        let plan = at_snapshot(
            session.connection(),
            &dataset.id,
            snapshot,
            &selection,
            &protected,
        )?;
        rules.extend(active_to_assertions(
            read::active_assertions(session, snapshot).map_err(|_| lake_error())?,
        ));
        const PROPOSED: &str = "preview-manual-merge";
        rules.extend(
            plan.records
                .iter()
                .filter(|member| *member != &plan.master)
                .map(|member| {
                    let pair = crate::canon_pair(&plan.master, member);
                    Assertion {
                        assertion_id: PROPOSED.into(),
                        rec_a_key: pair.0,
                        rec_b_key: pair.1,
                        kind: AssertionKind::Always,
                        active: true,
                    }
                }),
        );
        if check_contradiction_1(&rules).iter().any(|conflict| {
            conflict
                .always_assertion_ids
                .iter()
                .any(|id| id == PROPOSED)
        }) {
            return Err(Refusal(
                StatusCode::CONFLICT,
                "conflict",
                "this merge conflicts with existing match rules".into(),
            ));
        }
        Ok(plan)
    })
    .await
    .map_err(|issue| refused(issue.status()))?
}

async fn stage_merge(
    tx: &tokio_postgres::Transaction<'_>,
    principal: &Principal,
    (org_id, org, dataset_id): (&str, &str, &str),
    plan: Plan,
    key: &str,
) -> Result<StagedBatchApplied, tokio_postgres::Error> {
    let body = MergeGroupIn {
        records: plan.records.into_iter().collect(),
        master: plan.master,
        overrides: Vec::new(),
        review_id: None,
        apply_now: true,
    };
    let ids = insert_merge_group_actions(tx, principal, (org_id, org, dataset_id), &body).await?;
    let params = json!({"skip_ingest":true,"manual_merge_actions":ids});
    let job = pg::enqueue(
        tx,
        org_id,
        Some(dataset_id),
        "apply_corrections",
        0,
        Some(key),
        Some(&params),
        principal.provenance(),
    )
    .await?;
    Ok(receipt(ids, job.id))
}

fn receipt(action_ids: Vec<String>, apply_job: String) -> StagedBatchApplied {
    StagedBatchApplied {
        status: "staged",
        action_ids,
        apply_job,
    }
}
