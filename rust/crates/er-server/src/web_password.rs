//! Password sign-in, change and recovery for the private browser adapter.

use std::sync::LazyLock;

use argon2::{
    Algorithm, Argon2, Params, Version,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use er_entities::erweb::{audit, password_resets, sessions, users};
use er_ids::{IdFactory, UlidFactory};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio_postgres::Transaction;

use crate::{
    AppState, forwarded_traceparent_header, mail, pg,
    web_session::{self, Refusal, store},
};

// Match the work factor of the existing browser credential store. A missing
// account or password also pays for one verification.
const DECOY: &str = "$argon2id$v=19$m=19456,t=2,p=1$HUSSr+3e42DcFMGCd7vStQ$pOFmxoIIBzYDHgvCkPQQBlTkDHfqN3b5Wphs5jCiMwk";
static HASH_SLOTS: Semaphore = Semaphore::const_new(4);
static EMAIL: LazyLock<regex_lite::Regex> = LazyLock::new(|| {
    regex_lite::Regex::new(r"^(?:[A-Za-z0-9_'+\-]+\.)*[A-Za-z0-9_'+\-]*[A-Za-z0-9_+-]@(?:[A-Za-z0-9][A-Za-z0-9\-]*\.)+[A-Za-z]{2,}$").expect("browser email grammar")
});

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/web/password/login", post(login))
        .route("/internal/web/password/change", post(change))
        .route("/internal/web/password/reset", post(reset))
}

fn unavailable() -> Refusal {
    Refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "internal",
        "the account service is unavailable".into(),
    )
}

fn invalid(message: &'static str) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        message.into(),
    )
}

fn invalid_credentials() -> Refusal {
    Refusal(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "invalid email or password".into(),
    )
}

fn incorrect_password() -> Refusal {
    Refusal(
        StatusCode::FORBIDDEN,
        "forbidden",
        "that is not your current password".into(),
    )
}

fn expired_link() -> Refusal {
    Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "this reset link is no longer valid".into(),
    )
}

fn new_id() -> String {
    UlidFactory.new_id().to_ascii_lowercase()
}

fn valid_new_password(password: &str) -> bool {
    (12..=200).contains(&password.encode_utf16().count())
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Refusal> {
    let permit = HASH_SLOTS.acquire().await.map_err(|_| unavailable())?;
    er_obs::spawn_blocking_in_span(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| unavailable())
}

async fn verify_password(stored: Option<String>, password: String) -> Result<bool, Refusal> {
    blocking(move || {
        let phc = PasswordHash::new(stored.as_deref().unwrap_or(DECOY));
        let matches = phc.is_ok_and(|hash| {
            Argon2::default()
                .verify_password(password.as_bytes(), &hash)
                .is_ok()
        });
        matches && stored.is_some()
    })
    .await
}

pub(super) async fn hash_password(password: String) -> Result<String, Refusal> {
    blocking(move || {
        let params = Params::new(19_456, 2, 1, None).expect("existing password work factor");
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(|_| unavailable())
    })
    .await?
}

// Serialize credential checks that can issue or invalidate a session for this
// account. Hashing runs before the transaction takes this lock.
pub(super) async fn lock_account(tx: &Transaction<'_>, user_id: &str) -> Result<(), Refusal> {
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtext('erweb.password'), hashtext($1))",
        &[&user_id],
    )
    .await?;
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct Credentials {
    email: String,
    password: String,
}

async fn login(
    State(state): State<AppState>,
    body: Result<Json<Credentials>, JsonRejection>,
) -> Result<impl IntoResponse, Refusal> {
    let Json(input) = body.map_err(|_| invalid("email and password are required"))?;
    let (token, redirect) = authenticate(&state, input).await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"token":token,"redirect":redirect})),
    ))
}

pub(super) async fn authenticate(
    state: &AppState,
    input: Credentials,
) -> Result<(String, String), Refusal> {
    if input.email.encode_utf16().count() < 3 || input.password.is_empty() {
        return Err(invalid("email and password are required"));
    }
    let email = input.email.to_lowercase();
    let row = users::read::password_by_email(&*store(state).await?, &email)
        .await?
        .into_iter()
        .next();
    let hash = row.as_ref().and_then(|row| row.password_hash.clone());
    let matched = verify_password(hash.clone(), input.password).await?;
    let user = row
        .filter(|r| matched && !r.disabled)
        .ok_or_else(invalid_credentials)?;
    let mut db = store(state).await?;
    let tx = db.transaction().await?;
    lock_account(&tx, &user.id).await?;
    let user = users::read::lock_password(&tx, &user.id)
        .await?
        .into_iter()
        .next()
        .filter(|r| !r.disabled && r.password_hash == hash)
        .ok_or_else(invalid_credentials)?;
    let token = pg::random_token(32);
    sessions::create::login(&tx, &new_id(), &user.id, &pg::hash_secret(&token), false).await?;
    let role = if user.super_admin {
        "super_admin"
    } else {
        "user"
    };
    audit::create::web_event(
        &tx,
        &new_id(),
        &user.id,
        None,
        role,
        false,
        "auth.login",
        &json!({"method":"password"}),
        None,
        None,
    )
    .await?;
    let redirect = web_session::landing(&tx, &user.id, user.super_admin).await?;
    tx.commit().await?;
    Ok((token, redirect))
}

#[derive(Deserialize)]
pub(super) struct Change {
    current_password: String,
    new_password: String,
}

async fn change(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<Change>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    change_for_session(&state, &web_session::token_hash(&headers)?, &headers, body).await
}

pub(super) async fn change_for_session(
    state: &AppState,
    token_hash: &str,
    headers: &HeaderMap,
    body: Result<Json<Change>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    let mut db = store(state).await?;
    let tx = db.transaction().await?;
    let actor = web_session::resolve(&tx, token_hash)
        .await?
        .ok_or_else(web_session::signed_out)?;
    let Json(input) = body.map_err(|_| change_validation())?;
    if input.current_password.is_empty() || !valid_new_password(&input.new_password) {
        return Err(change_validation());
    }
    let current = users::read::password_by_email(&tx, &actor.email)
        .await?
        .into_iter()
        .next()
        .ok_or_else(web_session::signed_out)?;
    tx.commit().await?;
    drop(db);
    let original = current.password_hash.ok_or_else(|| {
        Refusal(
            StatusCode::CONFLICT,
            "conflict",
            "this account signs in with Google and has no password to change".into(),
        )
    })?;
    if !verify_password(Some(original.clone()), input.current_password).await? {
        return Err(incorrect_password());
    }
    let replacement = hash_password(input.new_password).await?;
    let mut db = store(state).await?;
    let tx = db.transaction().await?;
    lock_account(&tx, &actor.user_id).await?;
    let actor = web_session::resolve(&tx, token_hash)
        .await?
        .ok_or_else(web_session::signed_out)?;
    let current = users::read::password_by_email(&tx, &actor.email)
        .await?
        .into_iter()
        .next()
        .ok_or_else(web_session::signed_out)?;
    if current.password_hash.as_deref() != Some(original.as_str()) {
        return Err(incorrect_password());
    }
    sessions::delete::for_password(&tx, &actor.user_id, Some(&actor.session_id)).await?;
    users::update::password(&tx, &replacement, &actor.user_id).await?;
    let acting_role = actor
        .acting_role
        .as_deref()
        .unwrap_or(if actor.super_admin {
            "super_admin"
        } else {
            "user"
        });
    let trace = forwarded_traceparent_header(headers);
    audit::create::web_event(
        &tx,
        &new_id(),
        &actor.user_id,
        None,
        acting_role,
        actor.acting_org.is_some(),
        "auth.password_change",
        &json!({}),
        trace.as_deref().and_then(|v| v.split('-').nth(1)),
        Some(&actor.session_id),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"changed":true})))
}

fn change_validation() -> Refusal {
    invalid("current_password and a new_password of at least 12 characters are required")
}

async fn reset(
    State(state): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), Refusal> {
    reset_password(&state, body).await
}

pub(super) async fn reset_password(
    state: &AppState,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), Refusal> {
    let validation =
        || invalid("either {email} to request a link, or {token, new_password} to confirm");
    let Json(value) = body.map_err(|_| validation())?;
    if let (Some(token), Some(password)) = (value["token"].as_str(), value["new_password"].as_str())
        && !token.is_empty()
        && valid_new_password(password)
    {
        confirm_reset(state, token, password).await?;
        return Ok((StatusCode::OK, Json(json!({"reset":true}))));
    }
    let email = value["email"]
        .as_str()
        .filter(|s| s.len() <= 200 && EMAIL.is_match(s))
        .ok_or_else(validation)?;
    request_reset(state, email).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(
            json!({"requested":true,"message":"if that address has an account, a reset link is on its way"}),
        ),
    ))
}

async fn request_reset(state: &AppState, email: &str) -> Result<(), Refusal> {
    let mut db = store(state).await?;
    let Some(user) = users::read::password_by_email(&*db, &email.to_lowercase())
        .await?
        .into_iter()
        .next()
    else {
        return Ok(());
    };
    let tx = db.transaction().await?;
    lock_account(&tx, &user.id).await?;
    let eligible = users::read::lock_password(&tx, &user.id)
        .await?
        .into_iter()
        .any(|r| !r.disabled && r.password_hash.is_some());
    if !eligible {
        return Ok(());
    }
    let token = pg::random_token(32);
    let inserted =
        password_resets::create::request(&tx, &new_id(), &user.id, &pg::hash_secret(&token))
            .await?;
    tx.commit().await?;
    drop(db);
    if inserted != 0 {
        let link = format!("{}/reset/{token}", state.web_public_base_url);
        let message = mail::Message {
            to: email.into(),
            template: "password_reset".into(),
            params: [("link".into(), json!(link))].into(),
            org: None,
        };
        // Account discovery and mail backend outages have the same public reply.
        let _ = state.mail.send(&message).await;
    }
    Ok(())
}

async fn confirm_reset(state: &AppState, token: &str, password: &str) -> Result<(), Refusal> {
    let digest = pg::hash_secret(token);
    let row = password_resets::read::active(&*store(state).await?, &digest)
        .await?
        .into_iter()
        .next()
        .ok_or_else(expired_link)?;
    let replacement = hash_password(password.to_owned()).await?;
    let mut db = store(state).await?;
    let tx = db.transaction().await?;
    lock_account(&tx, &row.user_id).await?;
    if password_resets::update::consume(&tx, &digest, &row.user_id).await? != 1 {
        return Err(expired_link());
    }
    sessions::delete::for_password(&tx, &row.user_id, None).await?;
    users::update::password(&tx, &replacement, &row.user_id).await?;
    tx.commit().await?;
    Ok(())
}
