//! Workspace invitations consumed by the browser account service.
mod provider;
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use er_entities::erweb::{audit, invites, org_members, sessions, user_onboarding, users};
use er_ids::{IdFactory, UlidFactory};
pub(super) use provider::{invitation_offers, join_invitations};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use tokio_postgres::Transaction;

use crate::{
    AppState, pg, web_password,
    web_session::{self, Refusal},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/web/invitations/preview", post(preview))
        .route("/internal/web/invitations/accept", post(accept))
        .merge(provider::routes())
}

fn id() -> String {
    UlidFactory.new_id().to_ascii_lowercase()
}

fn invalid_link() -> Refusal {
    Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "this invitation is no longer valid".into(),
    )
}

fn validation(message: &str) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        message.to_owned(),
    )
}

#[derive(Deserialize)]
struct Link {
    token: String,
}

async fn preview(
    State(state): State<AppState>,
    Json(link): Json<Link>,
) -> Result<impl IntoResponse, Refusal> {
    let preview = preview_invitation(&state, &link.token).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(preview)))
}

pub(super) async fn preview_invitation(state: &AppState, token: &str) -> Result<Value, Refusal> {
    let db = web_session::store(state).await?;
    let offer = invites::read::preview(&*db, &pg::hash_secret(token))
        .await?
        .into_iter()
        .next()
        .ok_or_else(invalid_link)?;
    Ok(json!({
        "org":offer.org, "email":offer.email, "role":offer.role, "needs_account":offer.needs_account
    }))
}

#[derive(Deserialize)]
struct AcceptLink {
    token: String,
    input: Registration,
}

#[derive(Deserialize)]
pub(super) struct Registration {
    #[serde(default, deserialize_with = "optional_string")]
    password: Option<String>,
    #[serde(default, deserialize_with = "optional_string")]
    display_name: Option<String>,
}

// The public form accepts a missing field and requires a string when supplied.
fn optional_string<'de, D: Deserializer<'de>>(value: D) -> Result<Option<String>, D::Error> {
    String::deserialize(value).map(Some)
}

/// Both password and provider acceptance preserve an existing grant and its tour progress.
async fn grant(tx: &Transaction<'_>, offer: &str, org: &str, user: &str) -> Result<(), Refusal> {
    if org_members::create::from_invitation(tx, user, offer).await? > 0 {
        user_onboarding::create::member(tx, user, org, 1).await?;
    }
    invites::update::accept(tx, offer).await?;
    Ok(())
}

async fn accept(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<AcceptLink>, JsonRejection>,
) -> Result<impl IntoResponse, Refusal> {
    let Json(link) = body.map_err(|_| validation("password must be at least 12 characters"))?;
    let session = web_session::token_hash(&headers).ok();
    let (mut accepted, token) =
        accept_invitation(&state, &link.token, session.as_deref(), link.input).await?;
    accepted["session_token"] = json!(token);
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(accepted),
    ))
}

pub(super) async fn accept_invitation(
    state: &AppState,
    invitation: &str,
    session_hash: Option<&str>,
    input: Registration,
) -> Result<(Value, Option<String>), Refusal> {
    if input
        .password
        .as_ref()
        .is_some_and(|p| !(12..=200).contains(&p.encode_utf16().count()))
        || input
            .display_name
            .as_ref()
            .is_some_and(|n| n.encode_utf16().count() > 120)
    {
        return Err(validation("password must be at least 12 characters"));
    }
    let digest = pg::hash_secret(invitation);
    let mut db = web_session::store(state).await?;
    let offer = invites::read::preview(&*db, &digest)
        .await?
        .into_iter()
        .next()
        .ok_or_else(invalid_link)?;
    // Password hashing belongs outside the invitation and account row locks.
    let hash = match (offer.needs_account, input.password) {
        (true, Some(password)) => Some(web_password::hash_password(password).await?),
        _ => None,
    };
    let tx = db.transaction().await?;
    let locked = invites::read::lock_token(&tx, &digest)
        .await?
        .into_iter()
        .next()
        .ok_or_else(invalid_link)?;
    let user = id();
    let created = if let Some(hash) = hash.as_deref() {
        let name = input
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(&locked.email);
        users::create::invited(&tx, &user, &locked.email, name, Some(hash)).await? > 0
    } else {
        false
    };
    let (user, session, token, role, impersonating) = if created {
        let session = id();
        let token = pg::random_token(32);
        sessions::create::login(&tx, &session, &user, &pg::hash_secret(&token), false).await?;
        (user, session, Some(token), "user", false)
    } else {
        let existing = users::read::id_by_email(&tx, &locked.email)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| validation("a password of at least 12 characters is required"))?;
        let forbidden = || {
            Refusal(
                StatusCode::FORBIDDEN,
                "forbidden",
                format!(
                    "{} already has an account — sign in as them, then open this link again",
                    locked.email
                ),
            )
        };
        web_password::lock_account(&tx, &existing.id).await?;
        let digest = session_hash.ok_or_else(forbidden)?;
        let actor = web_session::resolve(&tx, digest)
            .await?
            .filter(|s| s.user_id == existing.id)
            .ok_or_else(forbidden)?;
        let role = if actor.super_admin {
            "super_admin"
        } else {
            "user"
        };
        let impersonating = actor.acting_org.is_some();
        (actor.user_id, actor.session_id, None, role, impersonating)
    };
    grant(&tx, &locked.id, &locked.org, &user).await?;
    audit::create::web_event(
        &tx,
        &id(),
        &user,
        Some(&locked.org),
        role,
        impersonating,
        "auth.invite.accept",
        &json!({"method":"link","created_account":created}),
        None,
        Some(&session),
    )
    .await?;
    tx.commit().await?;
    Ok((
        json!({"user_id":user,"org":locked.org,"created_account":created}),
        token,
    ))
}
