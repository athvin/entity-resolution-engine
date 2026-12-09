//! Provisioning status for a self-serve founder.
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use er_entities::erweb::{org_credentials, orgs_registry};
use serde::{Deserialize, Serialize};

use crate::{
    AppState, pg,
    web_session::{self, Refusal},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/internal/web/signup/status", post(status))
}

#[derive(Deserialize)]
struct StatusRequest {
    org: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Registered,
    Provisioning,
    ConfigReady,
    DatasetReady,
    KeysReady,
    Active,
}

#[derive(Serialize)]
struct SignupStatus {
    org: String,
    phase: Phase,
    failed: bool,
}

fn unknown_workspace() -> Refusal {
    Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "no such workspace".into(),
    )
}

async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<StatusRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let digest = web_session::token_hash(&headers)?;
    let identity = web_session::read_identity(&state, &digest).await?;
    let org = input.org.filter(|org| !org.is_empty()).ok_or_else(|| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "org is required".into(),
        )
    })?;
    if !crate::valid_org_name(&org) {
        return Err(unknown_workspace());
    }
    let db = web_session::store(&state).await?;
    let registration = orgs_registry::read::founder_status(&*db, &org, &identity.actor.user_id)
        .await?
        .into_iter()
        .next()
        .ok_or_else(unknown_workspace)?;
    let registered = registration.provision_state.as_deref();
    let (phase, failed) = current_phase(&db, &org, registered).await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(SignupStatus { org, phase, failed }),
    ))
}

async fn current_phase(
    db: &tokio_postgres::Client,
    org: &str,
    registered: Option<&str>,
) -> Result<(Phase, bool), Refusal> {
    let failed = registered == Some("failed");
    let Some(workspace) = pg::get_org(db, org).await? else {
        return Ok((Phase::Registered, failed));
    };
    if workspace.state == "failed" {
        return Ok((Phase::Provisioning, true));
    }
    if workspace.active_config_version.is_none() {
        return Ok((Phase::Provisioning, failed));
    }
    if pg::get_dataset(db, &workspace.id, "default")
        .await?
        .is_none()
    {
        return Ok((Phase::ConfigReady, failed));
    }
    let count = org_credentials::read::count_for_org(db, org)
        .await?
        .first()
        .and_then(|row| row.n)
        .unwrap_or_default();
    if count < 3 {
        return Ok((Phase::DatasetReady, failed));
    }
    if workspace.state == "active" && registered == Some("ready") {
        return Ok((Phase::Active, false));
    }
    Ok((Phase::KeysReady, failed))
}
