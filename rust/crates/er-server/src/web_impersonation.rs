//! Staff "view as tenant" mutations on an existing browser session.
use axum::extract::{State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::{Json, Router, routing::post};
use er_entities::erweb::{audit, sessions};
use er_ids::{IdFactory, UlidFactory};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::web_session::{self, Refusal, signed_out};
use crate::{AppState, Role, forwarded_traceparent_header};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/internal/web/impersonation", post(start).delete(stop))
}

#[derive(Deserialize)]
pub(super) struct View {
    org: String,
    role: String,
}

enum Change {
    Start(Option<View>),
    Stop,
}

async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<View>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    start_for_session(&state, &headers, &web_session::token_hash(&headers)?, body).await
}

async fn stop(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, Refusal> {
    stop_for_session(&state, &headers, &web_session::token_hash(&headers)?).await
}

pub(super) async fn start_for_session(
    state: &AppState,
    headers: &HeaderMap,
    hash: &str,
    body: Result<Json<View>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    change(
        state,
        headers,
        hash,
        Change::Start(body.ok().map(|Json(view)| view)),
    )
    .await
}

pub(super) async fn stop_for_session(
    state: &AppState,
    headers: &HeaderMap,
    hash: &str,
) -> Result<Json<Value>, Refusal> {
    change(state, headers, hash, Change::Stop).await
}

async fn change(
    state: &AppState,
    headers: &HeaderMap,
    hash: &str,
    change: Change,
) -> Result<Json<Value>, Refusal> {
    let mut client = web_session::store(state).await?;
    let tx = client.transaction().await?;
    // Take the write lock before resolve takes a shared lock. Concurrent stops
    // must see the preceding change and record at most one stop event.
    if sessions::read::lock_impersonation(&tx, hash)
        .await?
        .is_empty()
    {
        return Err(signed_out());
    }
    let actor = web_session::resolve(&tx, hash)
        .await?
        .ok_or_else(signed_out)?;
    let current = actor
        .acting_org
        .as_deref()
        .zip(actor.acting_role.as_deref());
    let view = match change {
        Change::Stop => None,
        Change::Start(request) => {
            if !actor.super_admin {
                return Err(Refusal(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "not found".into(),
                ));
            }
            let view = request
                .filter(|v| {
                    !v.org.is_empty()
                        && v.org.encode_utf16().count() <= 128
                        && Role::parse_key_role(&v.role).is_some()
                })
                .ok_or_else(|| {
                    Refusal(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "validation",
                        "org and role (viewer|steward|admin) are required".into(),
                    )
                })?;
            if er_entities::org::read::by_name(&tx, &view.org)
                .await?
                .is_empty()
            {
                return Err(Refusal(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    format!("no org '{}'", view.org),
                ));
            }
            Some(view)
        }
    };
    let target = view.as_ref().map(|v| (v.org.as_str(), v.role.as_str()));
    let (org, role) = target.unzip();
    sessions::update::impersonation(&tx, org, role, &actor.session_id).await?;
    let event = target
        .map(|(org, role)| ("impersonation.start", org, role))
        .or_else(|| current.map(|(org, role)| ("impersonation.stop", org, role)));
    if let Some((action, org, role)) = event {
        let trace = forwarded_traceparent_header(headers);
        // A start records the actor's previous effective role, even when a
        // staff member switches views. The requested role goes in the detail.
        let acting_role = current.map_or(
            if actor.super_admin {
                "super_admin"
            } else {
                "user"
            },
            |(_, role)| role,
        );
        audit::create::web_event(
            &tx,
            &UlidFactory.new_id().to_ascii_lowercase(),
            &actor.user_id,
            Some(org),
            acting_role,
            current.is_some(),
            action,
            &json!({ "role": role }),
            trace.as_deref().and_then(|value| value.split('-').nth(1)),
            Some(&actor.session_id),
        )
        .await?;
    }
    let result = if let Some(view) = &view {
        let expiry = sessions::read::identity(&tx, hash)
            .await?
            .first()
            .and_then(|row| row.acting_expires_at)
            .ok_or_else(signed_out)?;
        json!({"org":view.org,"role":view.role,"expires_at":expiry.to_rfc3339_opts(chrono::SecondsFormat::Millis,true)})
    } else {
        json!({"ok":true})
    };
    let action = event.map(|(action, _, _)| action);
    tx.commit().await?;
    if let Some(action) = action {
        tracing::info!(event = "er.audit.impersonation", action);
    }
    Ok(Json(result))
}
