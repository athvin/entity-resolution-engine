//! Private transport for the web adapter while it still issues opaque cookies.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use deadpool::managed::{Manager, Metrics, Object, Pool, RecycleResult};
use er_entities::erweb::{org_members, orgs_registry, sessions, users};
use er_ids::{IdFactory, UlidFactory};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_postgres::{Client, Transaction};

use crate::{AppState, Principal, Role, pg};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/web/session", get(context).delete(logout))
        .route("/internal/web/deploy-probe/session", post(deploy_probe))
}

pub(super) struct Refusal(pub StatusCode, pub &'static str, pub String);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "code": self.1, "message": self.2 }))).into_response()
    }
}

impl From<tokio_postgres::Error> for Refusal {
    fn from(error: tokio_postgres::Error) -> Self {
        tracing::error!(
            sqlstate = error.code().map(tokio_postgres::error::SqlState::code),
            "account database operation failed"
        );
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the account operation could not be completed".into(),
        )
    }
}

pub(super) fn signed_out() -> Refusal {
    Refusal(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "sign in to continue".into(),
    )
}

pub(super) fn token_hash(headers: &HeaderMap) -> Result<String, Refusal> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Session "))
        .filter(|s| !s.is_empty())
        .ok_or_else(signed_out)?;
    Ok(pg::hash_secret(token))
}

/// Renew before taking the shared identity lock, so concurrent reads cannot
/// each hold a share and then wait to upgrade to an exclusive lock.
pub(super) async fn resolve(
    tx: &Transaction<'_>,
    hash: &str,
) -> Result<Option<sessions::read::IdentityRow>, tokio_postgres::Error> {
    sessions::update::renew(tx, hash).await?;
    Ok(sessions::read::identity(tx, hash).await?.into_iter().next())
}

/// Browser identity and password transactions share this bounded pool. Handlers
/// using a connection-scoped audit actor own a fresh connection per request.
#[derive(Clone)]
pub(super) struct SessionStore(Pool<SessionConnections>);

pub(super) struct SessionConnections(String);

impl Manager for SessionConnections {
    type Type = Client;
    type Error = er_pg_tls::Error;

    async fn create(&self) -> Result<Client, Self::Error> {
        pg::connect(&self.0).await
    }

    async fn recycle(&self, client: &mut Client, _: &Metrics) -> RecycleResult<Self::Error> {
        // Check liveness and clear any session-level settings before reuse.
        client
            .batch_execute("RESET ALL")
            .await
            .map_err(er_pg_tls::Error::from)?;
        Ok(())
    }
}

impl SessionStore {
    pub(super) fn new(dsn: String) -> Self {
        // Match the existing browser database client's maximum. Each active
        // server process opens connections lazily, as concurrent reads need them.
        let pool = Pool::builder(SessionConnections(dsn))
            .max_size(10)
            .runtime(deadpool::Runtime::Tokio1)
            .wait_timeout(Some(Duration::from_secs(5)))
            .create_timeout(Some(Duration::from_secs(5)))
            .recycle_timeout(Some(Duration::from_secs(5)))
            .build()
            .expect("session pool timeouts have a Tokio runtime");
        Self(pool)
    }
}

pub(super) async fn store(state: &AppState) -> Result<Object<SessionConnections>, Refusal> {
    let unavailable = || {
        Refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "internal",
            "the session store is unavailable".into(),
        )
    };
    let sessions = state.web_sessions.as_ref().ok_or_else(unavailable)?;
    sessions.0.get().await.map_err(|_| unavailable())
}

fn database_error(error: tokio_postgres::Error) -> Refusal {
    tracing::error!(
        sqlstate = error.code().map(tokio_postgres::error::SqlState::code),
        "session database operation failed"
    );
    Refusal(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "the session operation could not be completed".into(),
    )
}

async fn context(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, Refusal> {
    let hash = token_hash(&headers)?;
    let identity = read_identity(&state, &hash).await?;
    let mut context = identity.public_context();
    context["sessionId"] = json!(identity.actor.session_id);
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(context)))
}

pub(super) async fn landing(
    tx: &Transaction<'_>,
    user_id: &str,
    super_admin: bool,
) -> Result<String, Refusal> {
    if let Some(first) = org_members::read::for_user(tx, user_id).await?.first() {
        return Ok(format!("/{}", first.org));
    }
    if super_admin {
        return Ok(orgs_registry::read::first_registered(tx)
            .await?
            .first()
            .map_or_else(|| "/admin".into(), |r| format!("/{}", r.org)));
    }
    Ok("/login?error=no-workspace".into())
}

pub(super) struct BrowserIdentity {
    pub actor: sessions::read::IdentityRow,
    pub grants: Vec<org_members::read::ForUserRow>,
}

/// Effective tenant role for both browser reads and transactional workspace writes.
pub(super) fn tenant_role(
    actor: &sessions::read::IdentityRow,
    member: Option<&str>,
    org: &str,
) -> Result<Role, Refusal> {
    let absent = || Refusal(StatusCode::NOT_FOUND, "not_found", "not found".into());
    if actor.super_admin
        && let Some(acting_org) = &actor.acting_org
    {
        if acting_org != org {
            return Err(absent());
        }
        return actor
            .acting_role
            .as_deref()
            .and_then(Role::parse_key_role)
            .ok_or_else(absent);
    }
    match member {
        Some(grant) => Role::parse_key_role(grant).ok_or_else(absent),
        None if actor.super_admin => Ok(Role::Admin),
        None => Err(absent()),
    }
}

pub(super) async fn read_identity(
    state: &AppState,
    hash: &str,
) -> Result<BrowserIdentity, Refusal> {
    let mut client = store(state).await?;
    let tx = client.transaction().await.map_err(database_error)?;
    let identity = resolve(&tx, hash)
        .await
        .map_err(database_error)?
        .ok_or_else(signed_out)?;
    let grants = org_members::read::for_user(&tx, &identity.user_id)
        .await
        .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok(BrowserIdentity {
        actor: identity,
        grants,
    })
}

impl BrowserIdentity {
    pub fn public_context(&self) -> Value {
        let identity = &self.actor;
        let impersonating = match (
            identity.acting_org.as_deref(),
            identity.acting_role.as_deref(),
            identity.acting_expires_at,
        ) {
            (Some(org), Some(role), Some(until)) => Some(json!({
                "org": org,
                "role": role,
                "expiresAt": until.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            })),
            _ => None,
        };
        let source = identity
            .super_admin
            .then_some(identity.super_admin_source.as_deref().unwrap_or("manual"));
        json!({
            "user": {
                "id": identity.user_id, "email": identity.email, "displayName": identity.display_name,
                "isSuperAdmin": identity.super_admin, "superAdminSource": source
            },
            "memberships": self.grants,
            "impersonating": impersonating
        })
    }
}

async fn deploy_probe(
    State(state): State<AppState>,
    principal: Principal,
) -> Result<impl IntoResponse, Refusal> {
    if principal.role != Role::Operator {
        return Err(Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "the deploy probe session requires the operator credential".into(),
        ));
    }
    const ORG: &str = "deploy-canary";
    const EMAIL: &str = "deploy-probe@canary.invalid";
    let mut client = store(&state).await?;
    let tx = client.transaction().await.map_err(database_error)?;
    let existing = users::read::id_by_email(&tx, EMAIL)
        .await
        .map_err(database_error)?;
    let user = if let Some(row) = existing.first() {
        row.id.clone()
    } else {
        let id = UlidFactory.new_id().to_ascii_lowercase();
        users::create::invited(&tx, &id, EMAIL, "Deploy probe", None)
            .await
            .map_err(database_error)?;
        id
    };
    org_members::create::founder_admin(&tx, &user, ORG, EMAIL)
        .await
        .map_err(database_error)?;
    org_members::update::set_role(&tx, "viewer", ORG, &user)
        .await
        .map_err(database_error)?;
    let session = UlidFactory.new_id().to_ascii_lowercase();
    let token = pg::random_token(32);
    sessions::create::login(&tx, &session, &user, &pg::hash_secret(&token), true)
        .await
        .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"session_token":token,"session_id":session,"user_id":user})),
    ))
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<StatusCode, Refusal> {
    let hash = token_hash(&headers)?;
    revoke(&state, &hash).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn revoke(state: &AppState, hash: &str) -> Result<(), Refusal> {
    let client = store(state).await?;
    sessions::delete::revoke(&*client, hash)
        .await
        .map_err(database_error)?;
    Ok(())
}
