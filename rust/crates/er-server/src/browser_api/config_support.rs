//! Read configuration diagnostics and write dictionaries from signed workspaces.

use axum::extract::{
    DefaultBodyLimit, Extension, Path, Query, RawQuery, State, rejection::JsonRejection,
};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{
    Json, Router,
    routing::{get, post},
};
use serde_json::json;

use super::config_versions::{MAX_YAML_UNITS, config_refusal};
use super::{
    Workspace, dataset_access, dataset_principal, operation_response, require_same_origin,
};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{
    AppState, BlockingEstimateQuery, DatasetProfileQuery, IgnoreWordsPut, LexiconPut, Principal,
    Role, SurvivorshipPreviewIn, SurvivorshipSuggestIn, TransformPreviewIn,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/orgs/{org}/datasets/{ds}/config/segments",
            get(segments),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/lexicon",
            get(lexicon).put(update_lexicon),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/ignore-words",
            get(ignore_words).put(update_ignore_words),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/blocking-estimate",
            get(blocking_estimate),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/survivorship/preview",
            post(survivorship_preview).layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/survivorship/suggest",
            post(survivorship_suggestion).layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/transforms/preview",
            post(transform_preview).layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route("/api/orgs/{org}/datasets/{ds}/profile", get(profile))
        .route("/api/orgs/{org}/datasets/{ds}/models", get(models))
}

async fn update_lexicon(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(target): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<LexiconPut>, JsonRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) =
        steward_write(&state, &web, &target, &headers, Method::PUT, "lexicon").await?;
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "pairs[{variant_a, variant_b}] required".into(),
        )
    };
    let Json(input) = input.map_err(|_| invalid())?;
    if input.pairs.len() > 2_000
        || input.pairs.iter().any(|pair| {
            !in_dictionary_bounds(&pair.variant_a) || !in_dictionary_bounds(&pair.variant_b)
        })
    {
        return Err(invalid());
    }
    let (org, ds) = target;
    match crate::save_lexicon(principal, state.0, org, ds, input, audit.as_ref()).await {
        Ok(saved) => Ok(Json(saved).into_response()),
        Err(response) => operation_response(*response).await,
    }
}

async fn update_ignore_words(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(target): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<IgnoreWordsPut>, JsonRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) =
        steward_write(&state, &web, &target, &headers, Method::PUT, "ignore-words").await?;
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "rows[{word, dictionary}] required".into(),
        )
    };
    let Json(input) = input.map_err(|_| invalid())?;
    if input.rows.len() > 2_000
        || input
            .rows
            .iter()
            .any(|row| !in_dictionary_bounds(&row.word) || !in_dictionary_bounds(&row.dictionary))
    {
        return Err(invalid());
    }
    let (org, ds) = target;
    match crate::save_ignore_words(principal, state.0, org, ds, input, audit.as_ref()).await {
        Ok((rows, apply_job)) => {
            Ok(Json(json!({"rows":rows,"apply_job":apply_job})).into_response())
        }
        Err(response) => operation_response(*response).await,
    }
}

fn in_dictionary_bounds(value: &str) -> bool {
    (1..=100).contains(&value.encode_utf16().count())
}

async fn steward_write(
    state: &AppState,
    web: &Workspace,
    target: &(String, String),
    headers: &HeaderMap,
    method: Method,
    operation: &str,
) -> Result<(Principal, Option<ImpersonatedMutation>), Refusal> {
    require_same_origin(web, headers)?;
    let (identity, principal) = dataset_access(state, target, headers).await?;
    let (org, ds) = target;
    if let Err(error) = crate::guard(&principal, org, Role::Steward) {
        return Err(config_refusal(error.into_response()).await);
    }
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        org,
        method,
        format!("/v1/orgs/{org}/datasets/{ds}/{operation}"),
        headers,
    );
    Ok((principal, audit))
}

async fn survivorship_suggestion(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(target): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<SurvivorshipSuggestIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = steward_write(
        &state,
        &web,
        &target,
        &headers,
        Method::POST,
        "survivorship/suggest",
    )
    .await?;
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "send an optional draft `yaml`, and nothing else".into(),
        )
    };
    let Json(input) = input.map_err(|_| invalid())?;
    if input
        .yaml
        .as_deref()
        .is_some_and(|yaml| !(1..=MAX_YAML_UNITS).contains(&yaml.encode_utf16().count()))
    {
        return Err(invalid());
    }
    let response = operation_response(
        crate::suggest_survivorship(
            principal,
            state.clone(),
            Path(target),
            HeaderMap::new(),
            Json(input),
        )
        .await
        .into_response(),
    )
    .await?;
    if let Some(audit) = audit {
        let client = crate::web_session::store(&state).await?;
        audit.record(&*client).await?;
        ImpersonatedMutation::log_success();
    }
    Ok(response)
}

async fn profile(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or_default()).unwrap_or_default();
    let mut params = DatasetProfileQuery::default();
    for (key, value) in pairs {
        match key.as_str() {
            "source" => params.source.get_or_insert(value),
            "subject" => params.subject.get_or_insert(value),
            "tier" => params.tier.get_or_insert(value),
            _ => continue,
        };
    }
    operation_response(
        crate::dataset_profile(principal, state, path, Query(params))
            .await
            .into_response(),
    )
    .await
}

async fn models(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    operation_response(
        crate::models_index(principal, state, path)
            .await
            .into_response(),
    )
    .await
}

async fn blocking_estimate(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or_default()).unwrap_or_default();
    let largest = pairs
        .into_iter()
        .find_map(|(key, value)| (key == "largest").then_some(value));
    operation_response(
        crate::blocking_estimate(
            principal,
            state,
            path,
            Query(BlockingEstimateQuery { largest }),
        )
        .await
        .into_response(),
    )
    .await
}

async fn survivorship_preview(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<SurvivorshipPreviewIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    let principal = preview_principal(&state, &web, &path, &headers).await?;
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "a draft yaml body is required".into(),
        )
    };
    let Json(input) = input.map_err(|_| invalid())?;
    if !(1..=MAX_YAML_UNITS).contains(&input.yaml.encode_utf16().count())
        || input
            .sample
            .is_some_and(|sample| !(1..=50).contains(&sample))
        || input.entity_ids.len() > 50
        || input
            .entity_ids
            .iter()
            .any(|id| !(1..=128).contains(&id.encode_utf16().count()))
    {
        return Err(invalid());
    }
    operation_response(
        crate::survivorship_preview(principal, state, path, Json(input))
            .await
            .into_response(),
    )
    .await
}

async fn transform_preview(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<TransformPreviewIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    let principal = preview_principal(&state, &web, &path, &headers).await?;
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "a draft yaml, a source and an attribute are required".into(),
        )
    };
    let Json(input) = input.map_err(|_| invalid())?;
    if !(1..=MAX_YAML_UNITS).contains(&input.yaml.encode_utf16().count())
        || !(1..=128).contains(&input.source.encode_utf16().count())
        || !(1..=64).contains(&input.attribute.encode_utf16().count())
        || input
            .sample
            .is_some_and(|sample| !(1..=100).contains(&sample))
    {
        return Err(invalid());
    }
    operation_response(
        crate::transform_preview(principal, state, path, Json(input))
            .await
            .into_response(),
    )
    .await
}

async fn preview_principal(
    state: &AppState,
    web: &Workspace,
    path: &(String, String),
    headers: &HeaderMap,
) -> Result<Principal, Refusal> {
    require_same_origin(web, headers)?;
    let principal = dataset_principal(state, path, headers).await?;
    if let Err(error) = crate::guard(&principal, &path.0, Role::Steward) {
        return Err(config_refusal(error.into_response()).await);
    }
    Ok(principal)
}

async fn segments(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    operation_response(
        crate::segments_catalog(principal, state, path)
            .await
            .into_response(),
    )
    .await
}

async fn lexicon(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    operation_response(
        crate::get_lexicon(principal, state, path)
            .await
            .into_response(),
    )
    .await
}

async fn ignore_words(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    operation_response(
        crate::get_ignore_words(principal, state, path)
            .await
            .into_response(),
    )
    .await
}
