//! Account settings and password recovery on the same origin as the browser.

use axum::extract::{Extension, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use super::{Workspace, require_same_origin, session_hash};
use crate::web_session::Refusal;
use crate::{AppState, web_identities, web_password};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/identities", get(methods).delete(unlink))
        .route("/api/auth/password", post(change_password))
        .route("/api/auth/password-reset", post(reset_password))
}

async fn methods(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, Refusal> {
    web_identities::list_for_session(&state, &session_hash(&headers)?).await
}

async fn unlink(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<web_identities::Method>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    web_identities::remove_for_session(&state, &session_hash(&headers)?, &headers, body).await
}

async fn change_password(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<web_password::Change>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    web_password::change_for_session(&state, &session_hash(&headers)?, &headers, body).await
}

async fn reset_password(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), Refusal> {
    require_same_origin(&web, &headers)?;
    web_password::reset_password(&state, body).await
}
