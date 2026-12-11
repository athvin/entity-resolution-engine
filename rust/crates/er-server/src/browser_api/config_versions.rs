//! Configuration history, drafts and publication for signed-in workspaces.

use axum::body::to_bytes;
use axum::extract::{DefaultBodyLimit, Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use serde::Serialize;
use serde_json::Value;

use super::ai_settings::assistant_access;
use super::dataset_setup::dataset_write;
use super::{Workspace, dataset_principal, not_found, require_same_origin};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{AppState, ConfigDraftCreated, ConfigIn, Role, pg};

const MAX_YAML_UNITS: usize = 512 * 1024;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/orgs/{org}/datasets/{ds}/config", get(active))
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/versions",
            get(list)
                .post(create)
                .layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/versions/{version}",
            get(detail),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/versions/{version}/publish",
            post(publish),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/starter",
            post(starter),
        )
}

async fn active(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    config_response(
        crate::active_config(principal, state, path)
            .await
            .into_response(),
    )
    .await
}

async fn list(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    config_response(
        crate::list_config_versions(principal, state, path)
            .await
            .into_response(),
    )
    .await
}

async fn detail(
    state: State<AppState>,
    Path((org, ds, version)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let dataset = (org, ds);
    let principal = dataset_principal(&state, &dataset, &headers).await?;
    config_response(
        crate::get_config_version(principal, state, Path((dataset.0, dataset.1, version)))
            .await
            .into_response(),
    )
    .await
}

async fn create(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<ConfigIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = dataset_write(
        &web,
        &state,
        &path,
        &headers,
        Method::POST,
        "/config/versions",
    )
    .await?;
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "a yaml body is required".into(),
        )
    };
    let Json(input) = body.map_err(|_| invalid())?;
    if !(1..=MAX_YAML_UNITS).contains(&input.yaml.encode_utf16().count()) {
        return Err(invalid());
    }
    let Path((org, ds)) = path;
    let response = config_response(
        crate::save_config_version(&principal, &state, org, &ds, input, audit.as_ref()).await,
    )
    .await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(response)
}

async fn publish(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, version)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let dataset = (org, ds);
    let (principal, audit) = dataset_write(
        &web,
        &state,
        &dataset,
        &headers,
        Method::POST,
        &format!("/config/versions/{version}/publish"),
    )
    .await?;
    let response = config_response(
        crate::publish_config_with_audit(
            principal,
            state.0,
            dataset.0,
            dataset.1,
            version,
            audit.as_ref(),
        )
        .await,
    )
    .await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(response)
}

#[derive(Serialize)]
struct StarterDraft {
    summary: String,
    version: ConfigDraftCreated,
}

async fn starter(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<StarterDraft>), Refusal> {
    require_same_origin(&web, &headers)?;
    let access = assistant_access(
        &state,
        &org,
        &ds,
        &headers,
        Role::Admin,
        "starter configs are unavailable",
    )
    .await?;
    let Some(dsn) = &state.dsn else {
        return Err(config_unavailable());
    };
    // Run the model call outside the session pool and without a database lock.
    let mut client = crate::connect_pg(dsn)
        .await
        .map_err(|_| config_unavailable())?;
    let dataset = pg::get_dataset(&client, &access.org_id, &ds)
        .await?
        .filter(|row| row.id == access.dataset_id && row.state != "purging")
        .ok_or_else(not_found)?;
    let current = match crate::published_config_text(&client, &dataset, &ds).await {
        Ok(current) => current,
        Err(response) => return Err(config_refusal(*response).await),
    };
    let proposal = match crate::ask_config_starter(
        &client,
        &dataset,
        &current,
        &access.provider,
        &access.model,
    )
    .await
    {
        Ok(proposal) => proposal,
        Err(response) => return Err(config_refusal(*response).await),
    };
    if let Some(audit) = ImpersonatedMutation::for_dataset_post(
        &access.actor,
        &org,
        &ds,
        "/config/starter",
        &headers,
    ) {
        audit.record(&client).await?;
        ImpersonatedMutation::log_success();
    }
    let yaml = crate::config_assist::overlay_starter(&current, &proposal.yaml).map_err(|why| {
        tracing::error!(
            line = why.location().map(|location| location.line()),
            "could not combine the starter with the published config"
        );
        Refusal(
            StatusCode::BAD_GATEWAY,
            "internal",
            "the model did not return a usable starter".into(),
        )
    })?;
    let config = match crate::load_config_str(&yaml) {
        Ok(config) => config,
        Err(error) => {
            return Err(config_refusal(crate::config_invalid(&error).into_response()).await);
        }
    };
    let config_hash = crate::config_hash(&config);

    let target = (org, ds);
    let (principal, draft_audit) = dataset_write(
        &web,
        &state,
        &target,
        &headers,
        Method::POST,
        "/config/versions",
    )
    .await?;
    pg::set_actor(&client, &principal.actor).await?;
    let tx = client.transaction().await?;
    // Use the same dataset lock as publication. The model saw mappings from
    // this revision, so a newer active version calls for a fresh proposal.
    let locked = er_entities::dataset::read::lock_for_source_draft(&tx, &dataset.id).await?;
    let locked = locked
        .first()
        .filter(|row| row.state != "purging")
        .ok_or_else(not_found)?;
    if locked.active_config_version != dataset.active_config_version {
        return Err(Refusal(
            StatusCode::CONFLICT,
            "conflict",
            "The active configuration changed. Request a new starter.".into(),
        ));
    }
    let version = pg::create_config_version(
        &tx,
        &dataset.org_id,
        Some(&dataset.id),
        &yaml,
        &config_hash,
        &principal.actor,
    )
    .await?;
    if let Some(audit) = &draft_audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if draft_audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok((
        StatusCode::CREATED,
        Json(StarterDraft {
            summary: proposal.summary,
            version: ConfigDraftCreated {
                org: target.0,
                version,
                config_hash,
                state: "draft",
            },
        }),
    ))
}

async fn config_response(response: Response) -> Result<Response, Refusal> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(config_refusal(response).await)
    }
}

fn config_unavailable() -> Refusal {
    Refusal(
        StatusCode::BAD_GATEWAY,
        "internal",
        "the configuration operation could not be completed".into(),
    )
}

async fn config_refusal(response: Response) -> Refusal {
    let status = response.status();
    let mut code = match status {
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::CONFLICT => "org_not_active",
        StatusCode::UNPROCESSABLE_ENTITY => "validation",
        StatusCode::BAD_GATEWAY => "internal",
        StatusCode::SERVICE_UNAVAILABLE => "lake_unavailable",
        _ => return config_unavailable(),
    };
    let body = to_bytes(response.into_body(), 32 * 1024)
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let message = body
        .as_ref()
        .and_then(|body| body["detail"].as_str())
        .unwrap_or_else(|| status.canonical_reason().unwrap_or("request refused"));
    if status == StatusCode::CONFLICT {
        code = if message.contains("writer lock") {
            "writer_locked"
        } else if message.contains("dataset") {
            "dataset_not_active"
        } else {
            "org_not_active"
        };
    }
    Refusal(status, code, message.to_owned())
}
