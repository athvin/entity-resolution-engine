//! Same-origin sign-in responses for the static login page and existing clients.

use std::path::Path;

use axum::extract::{Extension, Query, RawQuery, State, rejection::JsonRejection};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::services::ServeFile;

use super::{Workspace, cookie_value, not_found, require_same_origin};
use crate::web_session::Refusal;
use crate::{AppState, web_password, web_sso};

const SESSION_SECONDS: u32 = 30 * 24 * 60 * 60;
const ATTEMPT_SECONDS: u32 = 10 * 60;
const PENDING_SECONDS: u32 = 15 * 60;
const ATTEMPT_PATH: &str = "/api/auth/sso";
const ATTEMPT: &str = "er_sso_google";
pub(super) const PENDING: &str = "er_pending_identity";
const SESSION: &str = "er_session";

pub(super) fn routes(dir: &Path) -> Router<AppState> {
    Router::new()
        .route_service("/login", ServeFile::new(dir.join("login.html")))
        .route("/app-api/auth/sign-in-options", get(options))
        // Keep the password path covered by the existing edge rate limit and
        // the provider return URL registered with Google.
        .route("/api/auth/login", post(password))
        .route("/api/auth/sso/google/start", get(provider_start))
        .route("/api/auth/sso/google/callback", get(provider_callback))
}

async fn options(State(state): State<AppState>) -> Json<Value> {
    Json(web_sso::sign_in_options(&state))
}

#[derive(Deserialize)]
struct PasswordInput {
    #[serde(flatten)]
    credentials: web_password::Credentials,
    next: Option<String>,
}

async fn password(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<PasswordInput>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let Json(input) = body.map_err(|rejection| {
        let status = rejection.status();
        if status == StatusCode::PAYLOAD_TOO_LARGE {
            return Refusal(
                status,
                "payload_too_large",
                "the sign-in request is too large".into(),
            );
        }
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "email and password are required".into(),
        )
    })?;
    let (token, landing) = web_password::authenticate(&state, input.credentials).await?;
    let target = input
        .next
        .as_deref()
        .and_then(|path| {
            let origin = reqwest::Url::parse(&web.config.origin).ok()?;
            web_sso::local_path(path, &origin)
        })
        .unwrap_or(landing);
    let mut response = Json(json!({
        "ok": true,
        "redirect": target,
        "returnPathChecked": true,
    }))
    .into_response();
    set_session_cookie(&web, &mut response, &token)?;
    Ok(response)
}

pub(super) fn set_session_cookie(
    web: &Workspace,
    response: &mut Response,
    token: &str,
) -> Result<(), Refusal> {
    set_cookie(web, response, SESSION, token, "/", SESSION_SECONDS)
}

pub(super) fn clear_pending_cookie(
    web: &Workspace,
    response: &mut Response,
) -> Result<(), Refusal> {
    set_cookie(web, response, PENDING, "", "/", 0)
}

fn set_cookie(
    web: &Workspace,
    response: &mut Response,
    name: &str,
    value: &str,
    path: &str,
    max_age: u32,
) -> Result<(), Refusal> {
    let secure = if web.config.insecure_cookies {
        ""
    } else {
        "; Secure"
    };
    let mut value = HeaderValue::from_str(&format!(
        "{name}={value}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .map_err(|_| unavailable())?;
    value.set_sensitive(true);
    response.headers_mut().append(header::SET_COOKIE, value);
    Ok(())
}

fn unavailable() -> Refusal {
    Refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "internal",
        "the account service is unavailable".into(),
    )
}

fn with_session(headers: &mut HeaderMap) {
    // Browser requests authenticate by cookie. Discard any incoming value for
    // the private adapter's credential header.
    headers.remove(header::AUTHORIZATION);
    if let Some(token) = cookie_value(headers, SESSION)
        && let Ok(mut value) = HeaderValue::from_str(&format!("Session {token}"))
    {
        value.set_sensitive(true);
        headers.insert(header::AUTHORIZATION, value);
    }
}

async fn provider_start(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    mut headers: HeaderMap,
    Query(input): Query<web_sso::Start>,
) -> Result<Response, Refusal> {
    with_session(&mut headers);
    let decision = match web_sso::prepare(&state, &headers, input).await {
        Ok(decision) => decision,
        Err(Refusal(StatusCode::NOT_FOUND, _, _)) => return Err(not_found()),
        Err(_) => {
            return Ok(redirect(
                StatusCode::SEE_OTHER,
                "/login?error=sso_unavailable",
            ));
        }
    };
    let status = if decision.attempt.is_some() {
        StatusCode::FOUND
    } else {
        StatusCode::SEE_OTHER
    };
    let mut response = redirect(status, &decision.location);
    if let Some(attempt) = decision.attempt {
        set_cookie(
            &web,
            &mut response,
            ATTEMPT,
            &attempt,
            ATTEMPT_PATH,
            ATTEMPT_SECONDS,
        )?;
    }
    Ok(response)
}

async fn provider_callback(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    mut headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    with_session(&mut headers);
    let attempt = cookie_value(&headers, ATTEMPT);
    let decision =
        match web_sso::complete(&state, &headers, query.as_deref().unwrap_or(""), attempt).await {
            Ok(decision) => decision,
            Err(Refusal(StatusCode::NOT_FOUND, _, _)) => return Err(not_found()),
            Err(_) => web_sso::Decision {
                target: "/login?error=sso_unavailable".into(),
                session_token: None,
                session_max_age_seconds: None,
                pending_identity: None,
            },
        };
    let mut response = redirect(StatusCode::SEE_OTHER, &decision.target);
    set_cookie(&web, &mut response, ATTEMPT, "", ATTEMPT_PATH, 0)?;
    if let Some(token) = decision.session_token {
        set_cookie(
            &web,
            &mut response,
            SESSION,
            &token,
            "/",
            decision.session_max_age_seconds.unwrap_or(SESSION_SECONDS),
        )?;
    }
    let pending = decision.pending_identity.as_deref();
    set_cookie(
        &web,
        &mut response,
        PENDING,
        pending.unwrap_or(""),
        "/",
        pending.map_or(0, |_| PENDING_SECONDS),
    )?;
    Ok(response)
}

fn redirect(status: StatusCode, location: &str) -> Response {
    (status, [(header::LOCATION, location)]).into_response()
}
