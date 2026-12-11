//! Commands for the signed Results pages.

use axum::body::{Bytes, to_bytes};
use axum::extract::{
    Extension, Path, State,
    rejection::{BytesRejection, JsonRejection},
};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use serde_json::Value;

use super::record_corrections::{correction_response, parse};
use super::{Workspace, dataset_access, not_found, require_same_origin};
use crate::web_merge::{
    MergeConfirmation, MergeSelection, confirm_entity_merge, preview_entity_merge,
};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::web_unmerge::{SplitSelection, confirm_entity_split, preview_entity_split};
use crate::{AppState, Role, UnmergeIn, UnmergePreview, unmerge_entity_action};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/orgs/{org}/datasets/{ds}/golden-records/{entity}/merge/preview",
            post(merge_preview),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/golden-records/{entity}/merge/confirm",
            post(merge_confirm),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/golden-records/{entity}/split/preview",
            post(split_preview),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/golden-records/{entity}/split/confirm",
            post(split_confirm),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/golden-records/{entity}/unmerge",
            post(unmerge),
        )
}

async fn merge_preview(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, entity)): Path<(String, String, String)>,
    headers: HeaderMap,
    input: Result<Json<MergeSelection>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    if matches!(entity.as_str(), "." | "..") {
        return Err(not_found());
    }
    let dataset = (org, ds);
    let (_, principal) = dataset_access(&state, &dataset, &headers).await?;
    require_steward(&principal, &dataset.0)?;
    let Json(input) = input.map_err(|rejection| review_input(rejection, "merge"))?;
    match preview_entity_merge(&state, &dataset.0, &dataset.1, entity, input.target_id).await {
        Ok(result) => Ok(Json(result).into_response()),
        Err(refusal) => Err(review_error(refusal.into_response(), "merge").await),
    }
}

async fn merge_confirm(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, entity)): Path<(String, String, String)>,
    headers: HeaderMap,
    input: Result<Json<MergeConfirmation>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    if matches!(entity.as_str(), "." | "..") {
        return Err(not_found());
    }
    let dataset = (org, ds);
    let (identity, principal) = dataset_access(&state, &dataset, &headers).await?;
    let (org, ds) = (&dataset.0, &dataset.1);
    require_steward(&principal, org)?;
    let Json(input) = input.map_err(|rejection| review_input(rejection, "merge"))?;
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        org,
        Method::POST,
        format!("/internal/web/orgs/{org}/datasets/{ds}/entities/{entity}/merge/confirm"),
        &headers,
    );
    match confirm_entity_merge(&state, &principal, (org, ds), entity, input, audit.as_ref()).await {
        Ok(result) => Ok((StatusCode::CREATED, Json(result)).into_response()),
        Err(refusal) => Err(review_error(refusal.into_response(), "merge").await),
    }
}

async fn split_preview(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, entity)): Path<(String, String, String)>,
    headers: HeaderMap,
    input: Result<Json<SplitSelection>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    if matches!(entity.as_str(), "." | "..") {
        return Err(not_found());
    }
    let dataset = (org, ds);
    let (_, principal) = dataset_access(&state, &dataset, &headers).await?;
    require_steward(&principal, &dataset.0)?;
    let Json(input) = input.map_err(|rejection| review_input(rejection, "split"))?;
    match preview_entity_split(&state, (&dataset.0, &dataset.1), entity, input.records).await {
        Ok(result) => Ok(Json(result).into_response()),
        Err(refusal) => Err(review_error(refusal.into_response(), "split").await),
    }
}

async fn split_confirm(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, entity)): Path<(String, String, String)>,
    headers: HeaderMap,
    input: Result<Json<UnmergePreview>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    if matches!(entity.as_str(), "." | "..") {
        return Err(not_found());
    }
    let dataset = (org, ds);
    let (identity, principal) = dataset_access(&state, &dataset, &headers).await?;
    let (org, ds) = (&dataset.0, &dataset.1);
    require_steward(&principal, org)?;
    let Json(input) = input.map_err(|rejection| review_input(rejection, "split"))?;
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        org,
        Method::POST,
        format!("/internal/web/orgs/{org}/datasets/{ds}/entities/{entity}/split/confirm"),
        &headers,
    );
    match confirm_entity_split(&state, &principal, (org, ds), entity, input, audit.as_ref()).await {
        Ok(result) => Ok(Json(result).into_response()),
        Err(refusal) => Err(review_error(refusal.into_response(), "split").await),
    }
}

async fn unmerge(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, entity)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    if matches!(entity.as_str(), "." | "..") {
        return Err(not_found());
    }
    let dataset = (org, ds);
    let (identity, principal) = dataset_access(&state, &dataset, &headers).await?;
    require_steward(&principal, &dataset.0)?;
    let message = "records[] (member record_keys) is required";
    let input = parse::<UnmergeIn>(body, message)?;
    if !(1..=100).contains(&input.records.len()) || input.records.iter().any(String::is_empty) {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            message.into(),
        ));
    }
    let (org, ds) = &dataset;
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        org,
        Method::POST,
        format!("/v1/orgs/{org}/datasets/{ds}/golden-records/{entity}:unmerge"),
        &headers,
    );
    let result =
        unmerge_entity_action(principal, state, dataset, entity, input, audit.as_ref()).await;
    correction_response(result).await
}

fn require_steward(principal: &crate::Principal, org: &str) -> Result<(), Refusal> {
    crate::guard(principal, org, Role::Steward).map_err(|failure| {
        if failure.into_response().status() == StatusCode::NOT_FOUND {
            not_found()
        } else {
            Refusal(StatusCode::FORBIDDEN, "forbidden", "access denied".into())
        }
    })
}

fn review_input(rejected: JsonRejection, operation: &str) -> Refusal {
    if rejected.status() == StatusCode::UNSUPPORTED_MEDIA_TYPE {
        Refusal(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "validation",
            format!("send a JSON {operation} request"),
        )
    } else {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            format!("send a valid JSON {operation} request"),
        )
    }
}

async fn review_error(response: Response, operation: &str) -> Refusal {
    let status = response.status();
    let code = match status {
        StatusCode::BAD_REQUEST
        | StatusCode::UNSUPPORTED_MEDIA_TYPE
        | StatusCode::UNPROCESSABLE_ENTITY => "validation",
        StatusCode::UNAUTHORIZED => "unauthorized",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::CONFLICT => "conflict",
        StatusCode::PAYLOAD_TOO_LARGE => "payload_too_large",
        StatusCode::SERVICE_UNAVAILABLE => "lake_unavailable",
        _ => "internal",
    };
    let body: Option<Value> = match to_bytes(response.into_body(), 8192).await {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(_) => None,
    };
    let message = body
        .as_ref()
        .and_then(|value| {
            value["detail"]
                .as_str()
                .or_else(|| value["message"].as_str())
        })
        .map_or_else(
            || format!("could not prepare or confirm the {operation}"),
            str::to_owned,
        );
    Refusal(status, code, message)
}
