//! Signed browser entry points for durable jobs and run history.

use axum::body::Bytes;
use axum::extract::{Extension, Path, Query, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use serde::Deserialize;
use serde_json::json;

use super::{
    Workspace, browser_read, dataset_access, dataset_principal, operation_response,
    require_same_origin,
};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{
    AppState, ClearIn, EnqueueJob, ListJobsQuery, Role, RunEntityEventsQuery, RunJobOptions,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/orgs/{org}/datasets/{ds}/jobs", get(list))
        .route("/api/orgs/{org}/datasets/{ds}/jobs/submit", post(submit))
        .route("/api/orgs/{org}/datasets/{ds}/jobs/{job_id}", get(detail))
        .route(
            "/api/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks",
            get(tasks),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks/{task_id}/clear",
            post(clear_task),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/jobs/{job_id}/cancel",
            post(cancel),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/jobs/{job_id}/resume",
            post(resume),
        )
        .route("/api/orgs/{org}/datasets/{ds}/runs", get(history))
        .route(
            "/api/orgs/{org}/datasets/{ds}/runs/{run_id}/entity-events",
            get(events),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum BrowserJobKind {
    RunAllFull,
    RunAllIncremental,
    Correct,
    Train,
    ApplyCorrections,
}

impl BrowserJobKind {
    fn into_kind(self) -> String {
        match self {
            Self::RunAllFull => "run_all_full",
            Self::RunAllIncremental => "run_all_incremental",
            Self::Correct => "correct",
            Self::Train => "train",
            Self::ApplyCorrections => "apply_corrections",
        }
        .into()
    }
}

#[derive(Deserialize)]
struct BrowserJob {
    kind: BrowserJobKind,
    intent: String,
    params: Option<RunJobOptions>,
}

async fn submit(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<BrowserJob>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let (actor, principal) = dataset_access(&state, &path, &headers).await?;
    if let Err(error) = crate::guard(&principal, &path.0.0, Role::Steward) {
        return browser_read(error.into_response());
    }
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "kind and intent are required".into(),
        )
    };
    let Json(body) = body.map_err(|_| invalid())?;
    if !(8..=64).contains(&body.intent.len())
        || !body.intent.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(invalid());
    }
    let job = EnqueueJob {
        kind: body.kind.into_kind(),
        priority: 0,
        segment: None,
        params: body.params,
    };
    let Path((org, ds)) = path;
    let audit = ImpersonatedMutation::for_dataset_post(&actor.actor, &org, &ds, "/jobs", &headers);
    let response = operation_response(
        crate::create_job_with_key(
            principal,
            state,
            org,
            ds,
            job,
            Some(format!("ui:{}", body.intent)),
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

async fn list(
    State(state): State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    Query(params): Query<ListJobsQuery>,
) -> Result<Response, Refusal> {
    dataset_principal(&state, &path, &headers).await?;
    let Path((org, ds)) = path;
    match crate::jobs_for_dataset(&state, &org, &ds, params).await {
        Ok(jobs) => Ok(Json(jobs).into_response()),
        Err(response) => operation_response(*response).await,
    }
}

async fn detail(
    state: State<AppState>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let dataset = (org, ds);
    let principal = dataset_principal(&state, &dataset, &headers).await?;
    browser_read(
        crate::get_job(principal, state, Path((dataset.0, dataset.1, job_id)))
            .await
            .into_response(),
    )
}

async fn tasks(
    State(state): State<AppState>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let dataset = (org, ds);
    dataset_principal(&state, &dataset, &headers).await?;
    match crate::task_ledger_for_dataset(&state, &dataset.0, &dataset.1, &job_id).await {
        Ok(rows) => {
            let tasks: Vec<_> = rows
                .iter()
                .filter_map(super::task_facts::browser_task)
                .collect();
            Ok(Json(json!({"tasks": tasks})).into_response())
        }
        Err(response) => browser_read(*response),
    }
}

async fn clear_task(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, job_id, task_id)): Path<(String, String, String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let dataset = (org, ds);
    let (actor, principal) = dataset_access(&state, &dataset, &headers).await?;
    let (org, ds) = dataset;
    if let Err(error) = crate::guard(&principal, &org, Role::Steward) {
        return browser_read(error.into_response());
    }

    let input = if body.is_empty() {
        None
    } else {
        Some(serde_json::from_slice::<ClearIn>(&body).map_err(|_| {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "send valid task retry options".into(),
            )
        })?)
    };
    let audit = ImpersonatedMutation::for_dataset_post(
        &actor.actor,
        &org,
        &ds,
        &format!("/jobs/{job_id}/tasks/{task_id}/clear"),
        &headers,
    );
    let mut response = operation_response(
        crate::clear_job_task_response(
            principal,
            state,
            (org, ds, job_id, task_id),
            input,
            audit.as_ref(),
        )
        .await,
    )
    .await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    *response.status_mut() = StatusCode::OK;
    Ok(response)
}

async fn cancel(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let dataset = (org, ds);
    let (actor, principal) = dataset_access(&state, &dataset, &headers).await?;
    let audit = ImpersonatedMutation::for_dataset_post(
        &actor.actor,
        &dataset.0,
        &dataset.1,
        &format!("/jobs/{job_id}/cancel"),
        &headers,
    );
    let response = operation_response(
        crate::cancel_job_with_audit(
            principal,
            state.0,
            dataset.0,
            dataset.1,
            job_id,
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

async fn resume(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let dataset = (org, ds);
    let (actor, principal) = dataset_access(&state, &dataset, &headers).await?;
    let audit = ImpersonatedMutation::for_dataset_post(
        &actor.actor,
        &dataset.0,
        &dataset.1,
        &format!("/jobs/{job_id}/resume"),
        &headers,
    );
    let response = operation_response(
        crate::resume_job_with_audit(
            principal,
            state.0,
            dataset.0,
            dataset.1,
            job_id,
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

async fn history(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    browser_read(
        crate::runs_list(principal, state, path)
            .await
            .into_response(),
    )
}

async fn events(
    state: State<AppState>,
    Path((org, ds, run_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    params: Query<RunEntityEventsQuery>,
) -> Result<Response, Refusal> {
    let dataset = (org, ds);
    let principal = dataset_principal(&state, &dataset, &headers).await?;
    operation_response(
        crate::run_entity_events(
            principal,
            state,
            Path((dataset.0, dataset.1, run_id)),
            params,
        )
        .await
        .into_response(),
    )
    .await
}
