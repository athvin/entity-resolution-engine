//! Session-authenticated planning and confirmation for the dashboard.
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use serde::Deserialize;

use crate::web_session::{self, Refusal};
use crate::{
    AppState, Principal, Role, UnmergePreview, apply_unmerge, detail_err, guard, plan_unmerge,
    validate_unmerge_records,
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
struct SplitSelection {
    records: Vec<String>,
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

/// Steward: preview an entity split.
async fn preview(
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(body): Json<SplitSelection>,
) -> Result<Json<UnmergePreview>, StewardRefusal> {
    steward(&state, &headers, &org).await?;
    validate_unmerge_records(&body.records).map_err(StewardRefusal)?;
    let plan = plan_unmerge(&state, &org, &ds, &entity_id, body.records)
        .await
        .map_err(StewardRefusal)?;
    Ok(Json(plan.preview))
}

/// Steward: confirm an entity split preview.
async fn confirm(
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(expected): Json<UnmergePreview>,
) -> Result<Response, StewardRefusal> {
    let principal = steward(&state, &headers, &org).await?;
    validate_unmerge_records(&expected.records).map_err(StewardRefusal)?;
    let dsn = state.dsn.as_deref().ok_or_else(|| {
        StewardRefusal(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        )))
    })?;
    let plan = plan_unmerge(&state, &org, &ds, &entity_id, expected.records.clone())
        .await
        .map_err(StewardRefusal)?;
    if plan.preview != expected {
        return Err(StewardRefusal(Box::new(detail_err(
            StatusCode::CONFLICT,
            "the entity changed while you reviewed the split. Review the refreshed preview.",
        ))));
    }
    Ok(apply_unmerge(dsn, &principal, &org, &ds, &entity_id, plan, true).await)
}
