//! Workspace membership writes for the signed-in application. The private web
//! adapter forwards the opaque session token. API keys and operator tokens do
//! not identify a human session on these routes.

use axum::extract::{Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::patch};
use er_entities::erweb::{audit, org_members, sessions};
use er_ids::{IdFactory, UlidFactory};
use serde::Deserialize;
use serde_json::{Value, json};
use sessions::read::MembershipActorRow;
use sha2::{Digest, Sha256};
use tokio_postgres::Transaction;

use crate::{AppState, Role, forwarded_traceparent_header, pg};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/orgs/{org}/members/{user_id}",
        patch(change_role).delete(remove_member),
    )
}

#[derive(Deserialize)]
struct RoleChange {
    role: String,
}

enum Change {
    SetRole(Role),
    Remove,
}

struct Refusal(StatusCode, &'static str, String);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "code": self.1, "message": self.2 }))).into_response()
    }
}

fn database_error(error: tokio_postgres::Error) -> Refusal {
    tracing::error!(
        sqlstate = error.code().map(tokio_postgres::error::SqlState::code),
        "membership database operation failed"
    );
    Refusal(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "the membership change could not be completed".into(),
    )
}

fn signed_out() -> Refusal {
    Refusal(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "sign in to continue".into(),
    )
}

fn not_found() -> Refusal {
    Refusal(StatusCode::NOT_FOUND, "not_found", "not found".into())
}

fn conflict(message: &str) -> Refusal {
    Refusal(StatusCode::CONFLICT, "conflict", message.into())
}

async fn change_role(
    State(state): State<AppState>,
    Path((org, user_id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<RoleChange>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    let change = body
        .ok()
        .and_then(|Json(body)| Role::parse_key_role(&body.role))
        .map(Change::SetRole)
        .ok_or_else(|| {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "role must be viewer, steward or admin".into(),
            )
        });
    mutate(&state, &headers, &org, &user_id, change).await
}

async fn remove_member(
    State(state): State<AppState>,
    Path((org, user_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    mutate(&state, &headers, &org, &user_id, Ok(Change::Remove)).await
}

async fn mutate(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    target: &str,
    change: Result<Change, Refusal>,
) -> Result<Json<Value>, Refusal> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Session "))
        .filter(|s| !s.is_empty())
        .ok_or_else(signed_out)?;
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    let unavailable = || {
        Refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "internal",
            "the membership store is unavailable".into(),
        )
    };
    let dsn = state.dsn.as_deref().ok_or_else(unavailable)?;
    let mut client = pg::connect(dsn).await.map_err(|_| unavailable())?;
    let tx = client.transaction().await.map_err(database_error)?;
    let actor = sessions::read::membership_actor(&tx, &hash)
        .await
        .map_err(database_error)?
        .into_iter()
        .next()
        .ok_or_else(signed_out)?;

    if !crate::valid_org_name(org) {
        return Err(not_found());
    }

    // Every role change and removal takes the same transaction lock before
    // reading the roster. READ COMMITTED then sees the preceding writer.
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtext('erweb.membership'), hashtext($1))",
        &[&org],
    )
    .await
    .map_err(database_error)?;
    let context = org_members::read::change_context(&tx, org, &actor.user_id, target)
        .await
        .map_err(database_error)?;
    let [context] = context.as_slice() else {
        return Err(Refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "unable to read workspace roles".into(),
        ));
    };
    let acting_role = authorize(&actor, context.actor_role.as_deref(), org)?;
    let change = change?;
    if actor.user_id == target {
        match change {
            Change::Remove => {
                return Err(conflict("you cannot remove yourself from the workspace"));
            }
            Change::SetRole(role) if role != Role::Admin => {
                return Err(conflict(
                    "you cannot change your own role — ask another admin",
                ));
            }
            Change::SetRole(_) => {}
        }
    }
    let current = context.target_role.as_deref().ok_or_else(|| {
        Refusal(
            StatusCode::NOT_FOUND,
            "not_found",
            "not a member of this workspace".into(),
        )
    })?;
    if current == "admin"
        && !matches!(change, Change::SetRole(Role::Admin))
        && !context.has_other_admin
    {
        return Err(conflict(
            "this is the workspace's last admin — promote someone else first",
        ));
    }
    let (action, detail, response) = apply(&tx, org, target, change)
        .await
        .map_err(database_error)?;
    let trace = forwarded_traceparent_header(headers);
    audit::create::member_event(
        &tx,
        &UlidFactory.new_id().to_ascii_lowercase(),
        &actor.user_id,
        org,
        acting_role,
        actor.super_admin && actor.acting_org.is_some() && actor.acting_role.is_some(),
        action,
        &detail,
        trace.as_deref().and_then(|v| v.split('-').nth(1)),
        &actor.session_id,
    )
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok(Json(response))
}

fn authorize<'a>(
    actor: &'a MembershipActorRow,
    member_role: Option<&str>,
    org: &str,
) -> Result<&'a str, Refusal> {
    let insufficient = || {
        Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            format!("requires the admin role in {org}"),
        )
    };
    if actor.super_admin
        && let (Some(acting_org), Some(role)) = (&actor.acting_org, &actor.acting_role)
    {
        if acting_org != org {
            return Err(not_found());
        }
        return if role == "admin" {
            Ok(role.as_str())
        } else {
            Err(insufficient())
        };
    }
    if let Some(role) = member_role {
        if role != "admin" {
            return Err(insufficient());
        }
    } else if !actor.super_admin {
        return Err(not_found());
    }
    Ok(if actor.super_admin {
        "super_admin"
    } else {
        "user"
    })
}

async fn apply(
    tx: &Transaction<'_>,
    org: &str,
    target: &str,
    change: Change,
) -> Result<(&'static str, Value, Value), tokio_postgres::Error> {
    match change {
        Change::SetRole(role) => {
            org_members::update::set_role(tx, role.as_str(), org, target).await?;
            Ok((
                "member.role",
                json!({ "userId": target, "role": role.as_str() }),
                json!({ "user_id": target, "role": role.as_str() }),
            ))
        }
        Change::Remove => {
            org_members::delete::remove(tx, org, target).await?;
            Ok((
                "member.remove",
                json!({ "userId": target }),
                json!({ "removed": true }),
            ))
        }
    }
}
