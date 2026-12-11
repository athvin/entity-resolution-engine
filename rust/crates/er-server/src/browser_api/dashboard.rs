//! Dashboard reads use the same dataset and job ledger as the pipeline.

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use er_entities::job::JobWire;
use serde::Serialize;

use super::{dataset_principal, operation_response};
use crate::web_session::Refusal;
use crate::{AppState, ListJobsQuery, OrgDataQualityQuery};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/dashboard/jobs",
            get(summary),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/data-quality",
            get(data_quality),
        )
}

#[derive(Serialize)]
struct FirstResolution {
    delivered: bool,
    trained: bool,
    resolving: bool,
    precondition_failures: usize,
}

#[derive(Serialize)]
struct DashboardJobs<'a> {
    active_job: Option<&'a JobWire>,
    last_resolution: Option<&'a str>,
    last_error: Option<&'a str>,
    first_resolution: FirstResolution,
}

fn in_flight(state: &str) -> bool {
    matches!(
        state,
        "queued" | "dispatching" | "running" | "retrying" | "canceling"
    )
}

fn job_progress(jobs: &[JobWire]) -> DashboardJobs<'_> {
    let finished = jobs
        .iter()
        .find(|job| matches!(job.state.as_str(), "failed" | "succeeded" | "canceled"));
    let last_error = finished
        .filter(|job| job.state == "failed")
        .map(|job| job.error_class.as_deref().unwrap_or("unknown"));
    let last_resolution = jobs
        .iter()
        .find(|job| {
            job.state == "succeeded"
                && matches!(
                    job.kind.as_str(),
                    "run_all_full" | "run_all_incremental" | "correct" | "apply_corrections"
                )
        })
        .map(|job| job.id.as_str());
    DashboardJobs {
        active_job: jobs.iter().find(|job| in_flight(&job.state)),
        last_resolution,
        last_error,
        first_resolution: FirstResolution {
            delivered: jobs.iter().any(|job| job.kind == "run_all_incremental"),
            trained: jobs
                .iter()
                .any(|job| job.kind == "train" && job.state == "succeeded"),
            resolving: jobs
                .iter()
                .any(|job| job.kind == "run_all_full" && in_flight(&job.state)),
            precondition_failures: jobs
                .iter()
                .filter(|job| job.error_class.as_deref() == Some("precondition"))
                .count(),
        },
    }
}

async fn summary(
    State(state): State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    dataset_principal(&state, &path, &headers).await?;
    let Path((org, ds)) = path;
    let query = ListJobsQuery {
        limit: Some("20".into()),
        state: None,
    };
    match crate::jobs_for_dataset(&state, &org, &ds, query).await {
        Ok(jobs) => Ok(Json(job_progress(&jobs)).into_response()),
        Err(response) => operation_response(*response).await,
    }
}

async fn data_quality(
    State(state): State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: Query<OrgDataQualityQuery>,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    operation_response(
        crate::org_data_quality(principal, State(state), path, query)
            .await
            .into_response(),
    )
    .await
}
