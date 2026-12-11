//! Browser transport for workspace invitation links.

use std::path::Path as FilePath;

use axum::extract::{Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;
use tower_http::services::ServeFile;

use super::sign_in::set_session_cookie;
use super::{Workspace, require_same_origin, session_hash};
use crate::{AppState, web_invitations, web_session::Refusal};

pub(super) fn routes(dir: &FilePath) -> Router<AppState> {
    Router::new()
        .route_service("/invite/{token}", ServeFile::new(dir.join("invite.html")))
        .route("/api/invites/{token}", get(preview).post(accept))
}

async fn preview(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<Value>, Refusal> {
    web_invitations::preview_invitation(&state, &token)
        .await
        .map(Json)
}

async fn accept(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(token): Path<String>,
    headers: HeaderMap,
    input: Result<Json<web_invitations::Registration>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let Json(input) = input.map_err(|_| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "password must be at least 12 characters".into(),
        )
    })?;
    let session = session_hash(&headers).ok();
    let (accepted, session_token) =
        web_invitations::accept_invitation(&state, &token, session.as_deref(), input).await?;
    let mut output = (StatusCode::CREATED, Json(accepted)).into_response();
    if let Some(session_token) = session_token {
        set_session_cookie(&web, &mut output, &session_token)?;
    }
    Ok(output)
}
