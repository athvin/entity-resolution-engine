//! Configuration history, drafts and publication for signed-in workspaces.

use axum::body::to_bytes;
use axum::extract::{DefaultBodyLimit, Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{
    Json, Router,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ai_settings::assistant_access;
use super::dataset_setup::dataset_write;
use super::{Workspace, dataset_principal, identity, not_found, require_same_origin};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{AppState, ConfigDraftCreated, ConfigIn, Principal, Role, pg};

pub(super) const MAX_YAML_UNITS: usize = 512 * 1024;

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
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/explain",
            post(explain),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/draft-from-prose",
            post(draft_from_prose),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/promote",
            post(compare_configs).put(copy_config),
        )
}

#[derive(Deserialize)]
struct RuleToExplain {
    block: String,
    rule: String,
}

async fn explain(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<RuleToExplain>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    dataset_principal(&state, &path, &headers).await?;
    let (org, ds) = &path.0;
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            format!(
                "block must be one of {}, with a rule to explain",
                er_ai::config_assist::EXPLAINABLE_BLOCKS.join(", ")
            ),
        )
    };
    let Json(input) = input.map_err(|_| invalid())?;
    let rule = input
        .rule
        .trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'));
    if !(1..=8_000).contains(&rule.encode_utf16().count()) {
        return Err(invalid());
    }
    let request = er_ai::config_assist::explain_request(&input.block, rule).ok_or_else(invalid)?;
    let access = assistant_access(
        &state,
        org,
        ds,
        &headers,
        Role::Viewer,
        "rule explanation is unavailable",
    )
    .await?;
    let client = crate::web_session::store(&state).await?;
    let result = crate::ask_config_explanation(
        &client,
        (&access.org_id, &access.dataset_id),
        input.block,
        request,
        &access.provider,
        &access.model,
    )
    .await;
    let result = match result {
        Ok(result) => result,
        Err(response) => return Err(config_refusal(*response).await),
    };
    if let Some(audit) =
        ImpersonatedMutation::for_dataset_post(&access.actor, org, ds, "/config/explain", &headers)
    {
        audit.record(&*client).await?;
        ImpersonatedMutation::log_success();
    }
    let explanation = result.explanation.ok_or_else(|| {
        Refusal(
            StatusCode::BAD_GATEWAY,
            "internal",
            "the model did not return an explanation".into(),
        )
    })?;
    Ok(Json(
        json!({ "block": result.block, "explanation": explanation }),
    ))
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
    let (dataset, current) =
        reviewed_model_config(&client, &access.org_id, &access.dataset_id, &ds).await?;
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
    let version = save_reviewed_model_draft(
        &mut client,
        &dataset,
        &principal,
        &target.0,
        &yaml,
        draft_audit.as_ref(),
        "The active configuration changed. Request a new starter.",
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(StarterDraft {
            summary: proposal.summary,
            version,
        }),
    ))
}

#[derive(Deserialize)]
struct ProseInstruction {
    instruction: String,
}

async fn draft_from_prose(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(target): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<ProseInstruction>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), Refusal> {
    require_same_origin(&web, &headers)?;
    let (org, ds) = &target;
    let principal = dataset_principal(&state, &target, &headers).await?;
    if let Err(error) = crate::guard(&principal, org, Role::Admin) {
        return Err(config_refusal(error.into_response()).await);
    }
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "an instruction of 1 to 2000 characters is required".into(),
        )
    };
    let Json(input) = input.map_err(|_| invalid())?;
    let instruction = input
        .instruction
        .trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'));
    if !(1..=2_000).contains(&instruction.encode_utf16().count()) {
        return Err(invalid());
    }
    let access = assistant_access(
        &state,
        org,
        ds,
        &headers,
        Role::Admin,
        "rule authoring is unavailable",
    )
    .await?;
    let Some(dsn) = &state.dsn else {
        return Err(config_unavailable());
    };
    let mut client = crate::connect_pg(dsn)
        .await
        .map_err(|_| config_unavailable())?;
    let (dataset, current) =
        reviewed_model_config(&client, &access.org_id, &access.dataset_id, ds).await?;
    let proposal = match crate::ask_config_draft(
        &client,
        (&access.org_id, &access.dataset_id),
        &current,
        instruction,
        &access.provider,
        &access.model,
    )
    .await
    {
        Ok(proposal) => proposal,
        Err(response) => return Err(config_refusal(*response).await),
    };
    if let Some(audit) =
        ImpersonatedMutation::for_dataset_post(&access.actor, org, ds, "/config/draft", &headers)
    {
        audit.record(&client).await?;
        ImpersonatedMutation::log_success();
    }
    let Some(yaml) = proposal.yaml else {
        return Ok((
            StatusCode::OK,
            Json(json!({"drafted": false, "reason": proposal.summary})),
        ));
    };
    let (principal, audit) = dataset_write(
        &web,
        &state,
        &target,
        &headers,
        Method::POST,
        "/config/versions",
    )
    .await?;
    let version = save_reviewed_model_draft(
        &mut client,
        &dataset,
        &principal,
        org,
        &yaml,
        audit.as_ref(),
        "The active configuration changed. Request a new draft.",
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"drafted": true, "summary": proposal.summary, "version": version})),
    ))
}

async fn reviewed_model_config(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
    dataset_name: &str,
) -> Result<(pg::DatasetDetail, String), Refusal> {
    let dataset = pg::get_dataset(client, org_id, dataset_name)
        .await?
        .filter(|row| row.id == dataset_id && row.state != "purging")
        .ok_or_else(not_found)?;
    match crate::published_config_text(client, &dataset, dataset_name).await {
        Ok(current) => Ok((dataset, current)),
        Err(response) => Err(config_refusal(*response).await),
    }
}

#[derive(Deserialize)]
struct ConfigCopy {
    from: String,
    version: Option<i64>,
}

#[derive(Deserialize)]
struct ConfigComparison {
    against: String,
    version: Option<i64>,
}

async fn compare_configs(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds)): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<ConfigComparison>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    require_same_origin(&web, &headers)?;
    let Json(input) = input.map_err(|_| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "a comparison workspace is required".into(),
        )
    })?;
    let against = input.against.trim();
    validate_config_source(
        &org,
        against,
        input.version,
        "comparing a config against itself says nothing",
    )?;
    let actor = identity(&state, &headers).await?;
    authorize_config_exchange(&actor, &headers, &org, &ds, against).await?;
    let (mine, theirs) = tokio::try_join!(
        config_exchange_source(&state, &org, &ds, None),
        config_exchange_source(&state, against, "default", input.version),
    )?;
    Ok(Json(json!({
        "org": org,
        "against": against,
        "my_yaml": mine.yaml,
        "their_yaml": theirs.yaml,
        "my_version": mine.version,
        "their_version": theirs.version,
    })))
}

async fn copy_config(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds)): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<ConfigCopy>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), Refusal> {
    require_same_origin(&web, &headers)?;
    let Json(input) = input.map_err(|_| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "a source workspace is required".into(),
        )
    })?;
    let from = input.from.trim();
    validate_config_source(
        &org,
        from,
        input.version,
        "importing an org's config into itself would stage a draft nobody meant to make",
    )?;
    let actor = identity(&state, &headers).await?;
    let principal = authorize_config_exchange(&actor, &headers, &org, &ds, from).await?;
    let selected = config_exchange_source(&state, from, "default", input.version).await?;
    if selected.yaml.trim().is_empty() {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            format!("{from} has no published configuration to copy"),
        ));
    }
    let audit = ImpersonatedMutation::for_dataset_post(
        &actor.actor,
        &org,
        &ds,
        "/config/versions",
        &headers,
    );
    let response = config_response(
        crate::save_config_version(
            &principal,
            &state,
            org,
            &ds,
            ConfigIn {
                yaml: selected.yaml,
            },
            audit.as_ref(),
        )
        .await,
    )
    .await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    let bytes = to_bytes(response.into_body(), 32 * 1024)
        .await
        .map_err(|_| config_unavailable())?;
    let receipt: Value = serde_json::from_slice(&bytes).map_err(|_| config_unavailable())?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "imported_from": from,
            "imported_version": selected.version,
            "version": receipt,
        })),
    ))
}

fn validate_config_source(
    target: &str,
    source: &str,
    version: Option<i64>,
    same_workspace: &'static str,
) -> Result<(), Refusal> {
    let invalid = |message: &'static str| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            message.into(),
        )
    };
    if !(1..=64).contains(&source.encode_utf16().count()) {
        return Err(invalid("a source workspace name is required"));
    }
    if version.is_some_and(|version| !(1..=9_007_199_254_740_991).contains(&version)) {
        return Err(invalid("version must be a positive integer"));
    }
    if target.eq_ignore_ascii_case(source) {
        return Err(invalid(same_workspace));
    }
    Ok(())
}

async fn authorize_config_exchange(
    actor: &crate::web_session::BrowserIdentity,
    headers: &HeaderMap,
    org: &str,
    ds: &str,
    source: &str,
) -> Result<Principal, Refusal> {
    let principal = actor.tenant_principal(org, headers)?;
    if let Err(error) = crate::guard(&principal, org, Role::Admin) {
        return Err(config_refusal(error.into_response()).await);
    }
    if !crate::valid_org_name(ds) {
        return Err(not_found());
    }
    let source_principal = actor.tenant_principal(source, headers)?;
    if let Err(error) = crate::guard(&source_principal, source, Role::Admin) {
        return Err(config_refusal(error.into_response()).await);
    }
    Ok(principal)
}

async fn config_exchange_source(
    state: &AppState,
    org: &str,
    ds: &str,
    version: Option<i64>,
) -> Result<pg::ConfigVersionDetail, Refusal> {
    let Some(version) = version else {
        return match crate::published_dataset_config(state, org, ds).await {
            Ok((_, _, selected)) => Ok(selected),
            Err(response) => Err(config_refusal(*response).await),
        };
    };
    let client = crate::web_session::store(state).await?;
    let row = pg::get_org(&client, org).await?.ok_or_else(not_found)?;
    let dataset = pg::get_dataset(&client, &row.id, ds)
        .await?
        .filter(|dataset| dataset.state != "purging")
        .ok_or_else(not_found)?;
    pg::get_config_version(&client, &dataset.id, version)
        .await?
        .ok_or_else(not_found)
}

async fn save_reviewed_model_draft(
    client: &mut tokio_postgres::Client,
    dataset: &pg::DatasetDetail,
    principal: &Principal,
    org: &str,
    yaml: &str,
    audit: Option<&ImpersonatedMutation>,
    stale_message: &'static str,
) -> Result<ConfigDraftCreated, Refusal> {
    let config = match crate::load_config_str(yaml) {
        Ok(config) => config,
        Err(error) => {
            return Err(config_refusal(crate::config_invalid(&error).into_response()).await);
        }
    };
    let config_hash = crate::config_hash(&config);
    pg::set_actor(client, &principal.actor).await?;
    let tx = client.transaction().await?;
    // The model saw this version. Share publication's dataset lock before
    // committing a draft so a concurrent publish requires a new proposal.
    let locked = er_entities::dataset::read::lock_for_source_draft(&tx, &dataset.id).await?;
    let locked = locked
        .first()
        .filter(|row| row.state != "purging")
        .ok_or_else(not_found)?;
    if locked.active_config_version != dataset.active_config_version {
        return Err(Refusal(
            StatusCode::CONFLICT,
            "conflict",
            stale_message.into(),
        ));
    }
    let version = pg::create_config_version(
        &tx,
        &dataset.org_id,
        Some(&dataset.id),
        yaml,
        &config_hash,
        &principal.actor,
    )
    .await?;
    if let Some(audit) = audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(ConfigDraftCreated {
        org: org.into(),
        version,
        config_hash,
        state: "draft",
    })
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

pub(super) async fn config_refusal(response: Response) -> Refusal {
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
