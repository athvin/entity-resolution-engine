//! Complete the invitation using the provider identity held after sign-in.
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use er_entities::erweb::{audit, identities, invites, sessions, users};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_postgres::Transaction;

use crate::{
    AppState, forwarded_traceparent_header, pg, web_password,
    web_session::{self, Refusal},
    web_sso::PendingIdentity,
};

use super::{grant, id, validation};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/web/invitations/offers", post(offers))
        .route("/internal/web/invitations/join", post(join))
}

#[derive(Deserialize)]
struct View {
    pending: Option<String>,
    #[serde(default)]
    welcome: bool,
}

#[derive(Serialize)]
struct Offer {
    invite_id: String,
    org: String,
    org_name: String,
    role: String,
    invited_by: String,
    expires_at: chrono::DateTime<chrono::Utc>,
}

async fn offers(
    State(state): State<AppState>,
    Json(input): Json<View>,
) -> Result<impl IntoResponse, Refusal> {
    let body = invitation_offers(&state, input.pending.as_deref(), input.welcome).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)))
}

pub(crate) async fn invitation_offers(
    state: &AppState,
    pending: Option<&str>,
    welcome: bool,
) -> Result<serde_json::Value, Refusal> {
    let can_found = state
        .pending_signin
        .as_ref()
        .is_some_and(|signin| signin.can_found);
    if welcome && !can_found {
        return Ok(json!({"redirect":"/login?error=sso_no_access"}));
    }
    let identity = PendingIdentity::read(state, pending)?;
    let db = web_session::store(state).await?;
    let link_hash = (!welcome).then(|| identity.invite_hash()).flatten();
    let mut live = Vec::new();
    let mut expired = Vec::new();
    let offers = invites::read::offers(&*db, &identity.email, link_hash.as_deref()).await?;
    let now = chrono::Utc::now();
    for entry in offers {
        let offer = Offer {
            invite_id: entry.id,
            org_name: entry.org_name.unwrap_or_else(|| entry.org.clone()),
            org: entry.org,
            role: entry.role,
            invited_by: entry.invited_by.unwrap_or(entry.inviter_email),
            expires_at: entry.expires_at,
        };
        if offer.expires_at <= now {
            expired.push(offer);
        } else {
            live.push(offer);
        }
    }
    Ok(if welcome && !live.is_empty() {
        json!({"redirect":"/join"})
    } else {
        json!({"email":identity.email,"name":identity.name,"can_found":can_found,"live":live,"expired":expired})
    })
}

#[derive(Deserialize)]
struct Join {
    pending: Option<String>,
    input: serde_json::Value,
}

#[derive(Deserialize)]
struct Selection {
    invite_ids: Vec<String>,
}

fn choice_lost() -> Refusal {
    Refusal(
        StatusCode::CONFLICT,
        "conflict",
        "that invitation is no longer pending".into(),
    )
}

fn account_conflict() -> Refusal {
    Refusal(
        StatusCode::CONFLICT,
        "conflict",
        "this email has a password account — sign in with it, then link Google in Settings → Profile".into(),
    )
}

async fn resolve_account(
    tx: &Transaction<'_>,
    identity: &PendingIdentity,
) -> Result<(String, bool), Refusal> {
    let owner = identities::read::owner(tx, &identity.provider, &identity.sub)
        .await?
        .into_iter()
        .next();
    if let Some(owner) = owner {
        web_password::lock_account(tx, &owner.user_id).await?;
        let account = users::read::signin_account(tx, &owner.user_id)
            .await?
            .into_iter()
            .next()
            .filter(|u| !u.disabled)
            .ok_or_else(web_session::signed_out)?;
        // Removal also takes the account lock. The signed callback alone may
        // not restore a provider someone just removed from this account.
        if !identities::read::owner(tx, &identity.provider, &identity.sub)
            .await?
            .iter()
            .any(|current| current.user_id == account.id)
        {
            return Err(web_session::signed_out());
        }
        let admin = account.is_super_admin
            && account.super_admin_source.as_deref() != Some("google_domain");
        return Ok((account.id, admin));
    }
    let user = id();
    let name = identity.name.as_deref().unwrap_or(&identity.email);
    if users::create::invited(tx, &user, &identity.email, name, None).await? == 0 {
        return Err(account_conflict());
    }
    if identities::create::link(
        tx,
        &id(),
        &user,
        &identity.provider,
        &identity.sub,
        &identity.email,
        identity.hd.as_deref(),
        true,
    )
    .await?
        == 0
    {
        return Err(account_conflict());
    }
    Ok((user, false))
}

async fn join(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<Join>, JsonRejection>,
) -> Result<impl IntoResponse, Refusal> {
    let Json(input) = body.map_err(|_| validation("choose at least one workspace"))?;
    let (target, token) =
        join_invitations(&state, &headers, input.pending.as_deref(), input.input).await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"ok":true,"redirect":target,"session_token":token})),
    ))
}

pub(crate) async fn join_invitations(
    state: &AppState,
    headers: &HeaderMap,
    pending: Option<&str>,
    input: serde_json::Value,
) -> Result<(String, String), Refusal> {
    let identity = PendingIdentity::read(state, pending)?;
    let mut selected: Selection =
        serde_json::from_value(input).map_err(|_| validation("choose at least one workspace"))?;
    if !(1..=20).contains(&selected.invite_ids.len())
        || selected
            .invite_ids
            .iter()
            .any(|id| !(1..=64).contains(&id.encode_utf16().count()))
    {
        return Err(validation("choose at least one workspace"));
    }
    selected.invite_ids.sort_unstable();
    selected.invite_ids.dedup();

    let mut db = web_session::store(state).await?;
    let tx = db.transaction().await?;
    crate::web_sso::lock_subject(&tx, &identity.sub).await?;
    let link_hash = identity.invite_hash();
    let locked = invites::read::lock_choices(
        &tx,
        &json!(selected.invite_ids),
        &identity.email,
        link_hash.as_deref(),
    )
    .await?;
    if locked.len() != selected.invite_ids.len() {
        return Err(choice_lost());
    }
    let (user, admin) = resolve_account(&tx, &identity).await?;
    let mut orgs = Vec::with_capacity(locked.len());
    for offer in locked {
        grant(&tx, &offer.id, &offer.org, &user).await?;
        orgs.push(offer.org);
    }
    orgs.sort_unstable();
    let first = orgs.first().ok_or_else(choice_lost)?;
    let session = id();
    let token = pg::random_token(32);
    sessions::create::login(&tx, &session, &user, &pg::hash_secret(&token), false).await?;
    let traceparent = forwarded_traceparent_header(headers);
    let trace = traceparent
        .as_deref()
        .and_then(|header| header.split('-').nth(1));
    audit::create::web_event(
        &tx,
        &id(),
        &user,
        Some(first),
        if admin { "super_admin" } else { "user" },
        false,
        "auth.join",
        &json!({"method":identity.provider,"orgs":orgs}),
        trace,
        Some(&session),
    )
    .await?;
    tx.commit().await?;
    Ok((format!("/{first}"), token))
}
