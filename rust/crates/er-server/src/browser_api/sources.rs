//! Source setup operations shared with the customer API.
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Extension, Multipart, Path, Query, State, multipart::MultipartRejection,
        rejection::JsonRejection,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::json;

use super::{
    Workspace, browser_read, dataset_access, dataset_principal, identity, not_found,
    require_same_origin,
};
use crate::{
    AppState, ImportsRecentQuery, RequiredIdempotencyKey, ReviewedUpload, Role, SourceAnalysisIn,
    SourceDraftIn, SourceMappingIn, UploadImportQuery,
    web_session::{self, Refusal},
};
use crate::{source_activation::command::BrowserRequest, web_mutation_audit::ImpersonatedMutation};

pub(super) fn routes(max_import_bytes: usize) -> Router<AppState> {
    let capped_upload = post(upload).layer(DefaultBodyLimit::max(max_import_bytes));
    Router::new()
        .route("/app-api/orgs/{org}/datasets/{ds}", get(dataset))
        .route("/app-api/orgs/{org}/datasets/{ds}/sources", get(configured))
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/sources/mapping",
            post(mapping),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/sources/drafts",
            post(draft),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/sources/analysis",
            post(analysis),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/sources/activations",
            post(activate).layer(DefaultBodyLimit::max(
                max_import_bytes.saturating_add(128 * 1024),
            )),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/imports",
            capped_upload.clone(),
        )
        .route("/api/orgs/{org}/datasets/{ds}/imports", capped_upload)
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/sources/activations/{id}",
            get(activation),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/s3-ingest",
            get(ingest_status),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/imports/receipts",
            get(receipts),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/imports/receipts",
            get(receipts),
        )
}

async fn dataset(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    browser_read(
        crate::get_dataset_route(principal, state, path)
            .await
            .into_response(),
    )
}

async fn configured(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    browser_read(
        crate::configured_sources(principal, state, path)
            .await
            .into_response(),
    )
}

async fn activation(
    state: State<AppState>,
    Path((org, ds, id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &(org.clone(), ds.clone()), &headers).await?;
    if uuid::Uuid::parse_str(&id).is_err() {
        return Err(not_found());
    }
    browser_read(
        crate::source_activation_status(principal, state, Path((org, ds, id)))
            .await
            .into_response(),
    )
}

async fn receipts(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    Query(params): Query<ImportsRecentQuery>,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let (org, ds) = &*path;
    match crate::recent_import_receipts(&principal, &state, org, ds, params).await {
        Ok(items) => Ok(Json(json!({"items":items})).into_response()),
        Err(response) => browser_read(*response),
    }
}

async fn ingest_status(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    browser_read(
        crate::s3_ingest_state(principal, state, path)
            .await
            .into_response(),
    )
}

fn json_body<T>(body: Result<Json<T>, JsonRejection>, message: &str) -> Result<Json<T>, Refusal> {
    body.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Refusal(
                error.status(),
                "payload_too_large",
                "the request is too large".into(),
            )
        } else {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                message.into(),
            )
        }
    })
}

async fn write_response(response: Response) -> Result<Response, Refusal> {
    let status = response.status();
    let code = match status {
        StatusCode::PAYMENT_REQUIRED => "allowance_reached",
        StatusCode::CONFLICT => "conflict",
        StatusCode::PAYLOAD_TOO_LARGE => "payload_too_large",
        StatusCode::UNPROCESSABLE_ENTITY => "validation",
        _ => return browser_read(response),
    };
    let mut message = status
        .canonical_reason()
        .unwrap_or("request refused")
        .to_owned();
    if let Ok(body) = axum::body::to_bytes(response.into_body(), 32 * 1024).await
        && let Ok(body) = serde_json::from_slice::<serde_json::Value>(&body)
        && let Some(detail) = body["detail"].as_str()
    {
        detail.clone_into(&mut message);
    }
    Err(Refusal(status, code, message))
}

async fn audited_response(
    response: Response,
    audit: Option<&ImpersonatedMutation>,
) -> Result<Response, Refusal> {
    let response = write_response(response).await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(response)
}

async fn audited_proposal(
    state: &AppState,
    response: Response,
    audit: Option<&ImpersonatedMutation>,
) -> Result<Response, Refusal> {
    if response.status().is_success()
        && let Some(audit) = audit
    {
        let client = web_session::store(state).await?;
        audit.record(&*client).await?;
    }
    audited_response(response, audit).await
}

async fn mapping(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<SourceMappingIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let (actor, principal) = dataset_access(&state, &path, &headers).await?;
    let body = json_body(body, "send only the source column names")?;
    let (org, ds) = &*path;
    let audit =
        ImpersonatedMutation::for_dataset_post(&actor.actor, org, ds, "/source-mapping", &headers);
    let response = crate::propose_source_mapping(principal, State(state.clone()), path, body)
        .await
        .into_response();
    audited_proposal(&state, response, audit.as_ref()).await
}

async fn draft(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<SourceDraftIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let (actor, principal) = dataset_access(&state, &path, &headers).await?;
    let Json(body) = json_body(body, "send the reviewed source mapping")?;
    let Path((org, ds)) = path;
    let audit =
        ImpersonatedMutation::for_dataset_post(&actor.actor, &org, &ds, "/source-drafts", &headers);
    let response =
        crate::source_draft_response(principal, state, org, ds, body, audit.as_ref()).await;
    audited_response(response, audit.as_ref()).await
}

async fn analysis(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<SourceAnalysisIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let (actor, principal) = dataset_access(&state, &path, &headers).await?;
    let body = json_body(
        body,
        "send a delivered source or a sample of column statistics",
    )?;
    let (org, ds) = &*path;
    let audit =
        ImpersonatedMutation::for_dataset_post(&actor.actor, org, ds, "/source-analysis", &headers);
    // The model credential comes from the authorized workspace's Rust vault.
    let response = crate::analyse_source(
        principal,
        State(state.clone()),
        path,
        HeaderMap::new(),
        body,
    )
    .await
    .into_response();
    audited_proposal(&state, response, audit.as_ref()).await
}

async fn upload(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    query: Query<UploadImportQuery>,
    headers: HeaderMap,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let principal = dataset_principal(&state, &path, &headers).await?;
    let file = multipart.map_err(|_| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "send a multipart file".into(),
        )
    })?;
    write_response(
        crate::upload_import(principal, state, path, query, headers, file)
            .await
            .into_response(),
    )
    .await
}

async fn activate(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds)): Path<(String, String)>,
    headers: HeaderMap,
    key: Result<RequiredIdempotencyKey, Response>,
    body: Result<ReviewedUpload<SourceDraftIn>, Response>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let actor = identity(&state, &headers).await?;
    let principal = actor.tenant_principal(&org, &headers)?;
    if !crate::valid_org_name(&ds) {
        return Err(not_found());
    }
    if let Err(error) = crate::guard(&principal, &org, Role::Admin) {
        return browser_read(error.into_response());
    }
    let key = match key {
        Ok(key) => key,
        Err(response) => return write_response(response).await,
    };
    let body = match body {
        Ok(body) => body,
        Err(response) => return write_response(response).await,
    };
    let email = actor.actor.email.trim();
    let user = crate::acceptable_actor(email).then(|| email.to_owned());
    // Preserve the retry key across a page rollback. The session stays the
    // authority for the write and the recorded audit actor stays the person.
    let receipt_owner = if actor.actor.super_admin
        && actor.acting_org().is_none()
        && !actor.grants.iter().any(|grant| grant.org == org)
    {
        Some(crate::compose_actor("operator", user))
    } else {
        let db = web_session::store(&state).await?;
        er_entities::erweb::org_credentials::read::admin_key_id(&*db, &org)
            .await?
            .first()
            .map(|key| crate::compose_actor(&format!("key:{}", key.key_id), user))
    };
    let audit = ImpersonatedMutation::for_dataset_post(
        &actor.actor,
        &org,
        &ds,
        "/source-activations",
        &headers,
    );
    let browser = BrowserRequest {
        receipt_owner,
        audit: audit.as_ref(),
    };
    let response =
        crate::source_activation_response(principal, state, org, ds, key, Some(browser), body)
            .await;
    audited_response(response, audit.as_ref()).await
}
