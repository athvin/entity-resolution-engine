//! A workspace member's own first-run tour progress.

use axum::extract::{Extension, Query, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::{Json, Router, routing::get};
use chrono::{DateTime, SecondsFormat, Utc};
use er_entities::erweb::{orgs_registry, user_onboarding};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::{Workspace, identity, require_same_origin};
use crate::{
    AppState,
    web_session::{self, BrowserIdentity, Refusal},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/me/onboarding", get(read).patch(update))
}

#[derive(Deserialize)]
struct WorkspaceQuery {
    #[serde(default)]
    org: String,
}

fn require_membership(actor: &BrowserIdentity, org: &str) -> Result<(), Refusal> {
    if actor.grants.iter().any(|grant| grant.org == org) {
        return Ok(());
    }
    Err(Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "no such workspace".into(),
    ))
}

fn progress(row: user_onboarding::read::ProgressRow) -> Value {
    let date = |time: Option<DateTime<Utc>>| {
        time.map(|time| time.to_rfc3339_opts(SecondsFormat::Millis, true))
    };
    let old_version = row.tour_version < tour_version(&row.tour_kind);
    let finished = row.completed_at.is_some();
    let resume_at = (!old_version && row.started_at.is_some() && !finished)
        .then_some(row.last_step.as_deref())
        .flatten();
    json!({
        "kind": row.tour_kind,
        "version": row.tour_version,
        "offeredAt": date(row.offered_at),
        "startedAt": date(row.started_at),
        "completedAt": date(row.completed_at),
        "dismissedAt": date(row.dismissed_at),
        "lastStep": row.last_step,
        "offer": {
            "show": old_version || (!finished && row.dismissed_at.is_none()),
            "resumeAt": resume_at,
        },
    })
}

async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<WorkspaceQuery>,
) -> Result<Json<Value>, Refusal> {
    let actor = identity(&state, &headers).await?;
    if actor.acting_org().is_some() {
        return Ok(Json(json!({"onboarding":null,"workspace":query.org})));
    }
    require_membership(&actor, &query.org)?;
    let db = web_session::store(&state).await?;
    let (rows, names) = tokio::try_join!(
        user_onboarding::read::progress(&*db, &actor.actor.user_id, &query.org, None),
        orgs_registry::read::operator_display_name(&*db, &query.org),
    )?;
    let name = names
        .into_iter()
        .next()
        .map_or(query.org, |row| row.display_name);
    Ok(Json(json!({
        "onboarding":rows.into_iter().next().map(progress),
        "workspace":name,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Founder,
    Member,
}

impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Self::Founder => "founder",
            Self::Member => "member",
        }
    }
}

fn tour_version(kind: &str) -> i64 {
    match kind {
        "founder" | "member" => 1,
        _ => 0,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Patch {
    org: String,
    kind: Kind,
    #[serde(default, deserialize_with = "reported")]
    offered: bool,
    #[serde(default, deserialize_with = "reported")]
    started: bool,
    #[serde(default, deserialize_with = "reported")]
    completed: bool,
    #[serde(default, deserialize_with = "reported")]
    dismissed: bool,
    #[serde(default, deserialize_with = "step")]
    last_step: Option<String>,
}

fn reported<'de, D: Deserializer<'de>>(input: D) -> Result<bool, D::Error> {
    if bool::deserialize(input)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom(
            "a reported tour event must be true",
        ))
    }
}

fn step<'de, D: Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    let name = String::deserialize(input)?;
    if name.len() <= 64
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
    {
        Ok(Some(name))
    } else {
        Err(serde::de::Error::custom(
            "a tour step must be a kebab-case identifier",
        ))
    }
}

fn missing_tour() -> Refusal {
    Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "no first-run state in this workspace".into(),
    )
}

async fn update(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    input: Result<Json<Patch>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    let actor = identity(&state, &headers).await?;
    if actor.acting_org().is_some() {
        return Err(Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "tour progress is not recorded while viewing as a tenant".into(),
        ));
    }
    let Json(input) = input
        .ok()
        .filter(|Json(input)| !input.org.is_empty())
        .ok_or_else(|| {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "not a first-run state change".into(),
            )
        })?;
    require_membership(&actor, &input.org)?;
    let mut db = web_session::store(&state).await?;
    let tx = db.transaction().await?;
    let kind = input.kind.name();
    let user = &actor.actor.user_id;
    if user_onboarding::update::progress(
        &tx,
        user,
        &input.org,
        kind,
        tour_version(kind),
        input.offered,
        input.started,
        input.completed,
        input.dismissed,
        input.last_step.as_deref(),
        Utc::now(),
    )
    .await?
        == 0
    {
        return Err(missing_tour());
    }
    let row = user_onboarding::read::progress(&tx, user, &input.org, Some(kind))
        .await?
        .into_iter()
        .next()
        .ok_or_else(missing_tour)?;
    tx.commit().await?;
    Ok(Json(json!({"onboarding":progress(row)})))
}
