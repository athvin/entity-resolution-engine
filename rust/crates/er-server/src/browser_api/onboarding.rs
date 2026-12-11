//! Browser transport for the verified-provider join and workspace setup flows.

use std::path::Path;

use axum::extract::{Extension, Query, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::services::ServeFile;

use super::sign_in::{PENDING, clear_pending_cookie, set_session_cookie};
use super::{Workspace, cookie_value, require_same_origin, session_hash};
use crate::{AppState, web_invitations, web_session::Refusal, web_signup};

pub(super) fn routes(dir: &Path) -> Router<AppState> {
    Router::new()
        .route_service("/welcome", ServeFile::new(dir.join("welcome.html")))
        .route_service("/join", ServeFile::new(dir.join("join.html")))
        .route("/app-api/auth/onboarding/welcome", get(welcome))
        .route("/app-api/auth/onboarding/join", get(join_options))
        .route("/api/auth/join", post(join))
        .route("/api/auth/signup/workspace", post(register))
        .route("/api/auth/signup/status", get(status))
        .route("/api/auth/signup/retry", post(retry))
}

#[derive(Deserialize)]
struct Org {
    org: Option<String>,
}

async fn welcome(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<Org>,
) -> Result<Json<Value>, Refusal> {
    if let (Some(org), Ok(digest)) = (input.org, session_hash(&headers)) {
        match web_signup::workspace_resume(&state, &digest, Some(org)).await {
            Ok(workspace) => return Ok(Json(json!({"workspace":workspace}))),
            Err(Refusal(StatusCode::UNAUTHORIZED | StatusCode::NOT_FOUND, _, _)) => {}
            Err(error) => return Err(error),
        }
    }
    offers(&state, &headers, true).await
}

async fn join_options(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    offers(&state, &headers, false).await
}

async fn offers(
    state: &AppState,
    headers: &HeaderMap,
    welcome: bool,
) -> Result<Json<Value>, Refusal> {
    match web_invitations::invitation_offers(state, cookie_value(headers, PENDING), welcome).await {
        Ok(body) => Ok(Json(body)),
        Err(Refusal(StatusCode::UNAUTHORIZED, _, _)) => {
            Ok(Json(json!({"redirect":"/login?error=sso_state"})))
        }
        Err(error) => Err(error),
    }
}

async fn join(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let (redirect, token) = web_invitations::join_invitations(
        &state,
        &headers,
        cookie_value(&headers, PENDING),
        body.map_or(Value::Null, |Json(body)| body),
    )
    .await?;
    let mut response = Json(json!({"ok":true,"redirect":redirect})).into_response();
    set_session_cookie(&web, &mut response, &token)?;
    clear_pending_cookie(&web, &mut response)?;
    Ok(response)
}

async fn register(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Response, web_signup::SignupFailure> {
    require_same_origin(&web, &headers)?;
    let (org, token) = web_signup::register_workspace(
        &state,
        &headers,
        cookie_value(&headers, PENDING),
        Some(body.map_or(Value::Null, |Json(body)| body)),
    )
    .await?;
    let mut response = (
        StatusCode::CREATED,
        Json(json!({"org":org,"state":"provisioning"})),
    )
        .into_response();
    set_session_cookie(&web, &mut response, &token)?;
    clear_pending_cookie(&web, &mut response)?;
    Ok(response)
}

async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<Org>,
) -> Result<Json<web_signup::SignupStatus>, Refusal> {
    web_signup::workspace_status(&state, &session_hash(&headers)?, input.org)
        .await
        .map(Json)
}

async fn retry(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<Org>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    let org = body.ok().and_then(|Json(input)| input.org);
    web_signup::retry_workspace(&state, &headers, &session_hash(&headers)?, org)
        .await
        .map(Json)
}
