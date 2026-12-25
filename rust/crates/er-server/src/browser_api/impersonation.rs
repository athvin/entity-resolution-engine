//! Same-origin browser adapter for staff view changes.

use axum::extract::{Extension, State, rejection::JsonRejection};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::post};
use serde_json::Value;

use super::{Workspace, require_same_origin, session_hash};
use crate::{AppState, web_impersonation, web_session::Refusal};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/impersonation", post(start).delete(stop))
}

async fn start(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<web_impersonation::View>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    web_impersonation::start_for_session(&state, &headers, &session_hash(&headers)?, body).await
}

async fn stop(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    web_impersonation::stop_for_session(&state, &headers, &session_hash(&headers)?).await
}
