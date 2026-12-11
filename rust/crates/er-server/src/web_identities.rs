//! The signed-in account's linked sign-in methods.
use axum::extract::{State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use chrono::{DateTime, SecondsFormat, Utc};
use er_entities::erweb::{audit, identities};
use er_ids::{IdFactory, UlidFactory};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::web_session::{Refusal, resolve, signed_out, store, token_hash};
use crate::{AppState, forwarded_traceparent_header, web_password};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/internal/web/identities", get(list).delete(remove))
}

fn timestamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, Refusal> {
    list_for_session(&state, &token_hash(&headers)?).await
}

pub(super) async fn list_for_session(state: &AppState, hash: &str) -> Result<Response, Refusal> {
    let mut client = store(state).await?;
    let tx = client.transaction().await?;
    let actor = resolve(&tx, hash).await?.ok_or_else(signed_out)?;
    let methods = identities::read::for_user(&tx, &actor.user_id).await?;
    tx.commit().await?;
    let identities: Vec<_> = methods
        .into_iter()
        .map(|method| {
            json!({
                "id": method.id,
                "provider": method.provider,
                "email_at_link": method.email_at_link,
                "created_at": timestamp(method.created_at),
                "last_login_at": method.last_login_at.map(timestamp),
            })
        })
        .collect();
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "identities": identities, "has_password": actor.has_password, "google_available":state.google_sso.is_some()
        })),
    ).into_response())
}

#[derive(Deserialize)]
pub(super) struct Method {
    id: String,
}

fn absent() -> Refusal {
    Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "no such sign-in method on your account".into(),
    )
}

async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<Method>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    remove_for_session(&state, &token_hash(&headers)?, &headers, body).await
}

pub(super) async fn remove_for_session(
    state: &AppState,
    hash: &str,
    headers: &HeaderMap,
    body: Result<Json<Method>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    let mut client = store(state).await?;
    // Identify the account first, then acquire the same lock as password changes
    // before taking any session row lock in the write transaction.
    let tx = client.transaction().await?;
    let user = resolve(&tx, hash).await?.ok_or_else(signed_out)?.user_id;
    tx.commit().await?;
    let method = body
        .ok()
        .map(|Json(method)| method)
        .filter(|method| (1..=64).contains(&method.id.encode_utf16().count()))
        .ok_or_else(|| {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "id is required".into(),
            )
        })?;

    let tx = client.transaction().await?;
    web_password::lock_account(&tx, &user).await?;
    let actor = resolve(&tx, hash)
        .await?
        .filter(|actor| actor.user_id == user)
        .ok_or_else(signed_out)?;
    let methods = identities::read::for_user(&tx, &user).await?;
    let owned = methods
        .iter()
        .find(|owned| owned.id == method.id)
        .ok_or_else(absent)?;
    if !actor.has_password && methods.len() == 1 {
        return Err(Refusal(
            StatusCode::CONFLICT,
            "conflict",
            "this is the only way into your account — it has no password, so it cannot be unlinked"
                .into(),
        ));
    }
    if identities::delete::remove(&tx, &user, &method.id).await? == 0 {
        return Err(absent());
    }
    let role = actor
        .acting_role
        .as_deref()
        .filter(|_| actor.acting_org.is_some() && actor.acting_expires_at.is_some());
    let trace = forwarded_traceparent_header(headers);
    audit::create::web_event(
        &tx,
        &UlidFactory.new_id().to_ascii_lowercase(),
        &user,
        None,
        role.unwrap_or(if actor.super_admin {
            "super_admin"
        } else {
            "user"
        }),
        role.is_some(),
        "auth.identity.unlink",
        &json!({"provider":owned.provider}),
        trace.as_deref().and_then(|value| value.split('-').nth(1)),
        Some(&actor.session_id),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"unlinked":true})))
}
