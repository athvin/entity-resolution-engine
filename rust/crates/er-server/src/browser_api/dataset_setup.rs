//! Browser entry points for the shared dataset registry and provisioning job.

use axum::extract::{Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use serde::{Deserialize, Deserializer};

use super::{
    Workspace, browser_read, dataset_access, dataset_principal, identity, operation_response,
    require_same_origin,
};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{AppState, DatasetIn, DatasetTransition, Principal, Role};

const TOUR_SAMPLE: &str = "meridian-sample";

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/orgs/{org}/datasets",
            get(super::datasets).post(create),
        )
        .route("/api/orgs/{org}/datasets/{ds}", get(detail).patch(rename))
        .route("/api/orgs/{org}/datasets/{ds}/suspend", post(suspend))
        .route("/api/orgs/{org}/datasets/{ds}/resume", post(resume))
}

#[derive(Deserialize)]
struct Create {
    name: String,
    #[serde(default, deserialize_with = "present")]
    display_name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    entity_type: Option<String>,
    #[serde(default, deserialize_with = "present")]
    sample: Option<bool>,
}

#[derive(Deserialize)]
struct Rename {
    #[serde(deserialize_with = "Option::deserialize")]
    display_name: Option<String>,
}

// In creation fields may be omitted. A present value must match its concrete type.
fn present<'de, D, T>(input: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(input).map(Some)
}

fn validation(message: impl Into<String>) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        message.into(),
    )
}

fn display_name(raw: Option<String>, invalid: &str) -> Result<Option<String>, Refusal> {
    raw.map(|raw| {
        let label = raw.trim();
        if (1..=200).contains(&label.encode_utf16().count()) {
            Ok(label.to_owned())
        } else {
            Err(validation(invalid))
        }
    })
    .transpose()
}

fn require_admin(principal: Principal, org: &str) -> Result<Principal, Refusal> {
    if principal.role < Role::Admin {
        return Err(Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            format!("requires the admin role in {org}"),
        ));
    }
    Ok(principal)
}

async fn create(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<String>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let actor = identity(&state, &headers).await?;
    let principal = require_admin(actor.tenant_principal(&path, &headers)?, &path)?;
    let invalid = "a name is required";
    let Json(input) = body.map_err(|_| validation(invalid))?;
    let name = input.name.trim();
    let display_name = display_name(input.display_name, invalid)?;
    if !(1..=64).contains(&name.encode_utf16().count())
        || input.sample == Some(false)
        || input
            .entity_type
            .as_deref()
            .is_some_and(|value| crate::provision::parse_entity_type(value).is_none())
    {
        return Err(validation(invalid));
    }
    if !crate::valid_org_name(name) {
        return Err(validation(
            "a dataset name is lowercase letters, digits, dashes and underscores, starting with a letter or digit",
        ));
    }
    if crate::RESERVED_DATASET_NAMES.contains(&name) {
        return Err(validation(format!(
            "\"{name}\" is reserved — pick another name"
        )));
    }
    let sample = input.sample == Some(true);
    if sample && (!web.config.tours || name != TOUR_SAMPLE) {
        return Err(validation(format!(
            "only the tour's sample dataset, \"{TOUR_SAMPLE}\", can be a sample"
        )));
    }
    let shared = DatasetIn {
        name: name.to_owned(),
        display_name,
        entity_type: input.entity_type,
        config_path: None,
        env: std::collections::BTreeMap::new(),
        drop_root: None,
        s3_ingest_bucket: None,
        s3_ingest_prefix: None,
        sample: input.sample,
    };
    let audit = ImpersonatedMutation::for_workspace(
        &actor.actor,
        &path,
        Method::POST,
        format!("/v1/orgs/{}/datasets", path.0),
        &headers,
    );
    audit_response(
        crate::create_dataset_with_access(
            principal,
            state.0,
            path.0,
            shared,
            sample,
            audit.as_ref(),
        )
        .await,
        audit.as_ref(),
    )
    .await
}

async fn detail(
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

pub(super) async fn dataset_write(
    web: &Workspace,
    state: &AppState,
    path: &(String, String),
    headers: &HeaderMap,
    method: Method,
    suffix: &str,
) -> Result<(Principal, Option<ImpersonatedMutation>), Refusal> {
    require_same_origin(web, headers)?;
    let (actor, principal) = dataset_access(state, path, headers).await?;
    let (org, ds) = path;
    let principal = require_admin(principal, org)?;
    let audit = ImpersonatedMutation::for_workspace(
        &actor.actor,
        org,
        method,
        format!("/v1/orgs/{org}/datasets/{ds}{suffix}"),
        headers,
    );
    Ok((principal, audit))
}

async fn audit_response(
    response: Response,
    audit: Option<&ImpersonatedMutation>,
) -> Result<Response, Refusal> {
    let response = operation_response(response).await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(response)
}

async fn rename(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<Rename>, JsonRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) =
        dataset_write(&web, &state, &path, &headers, Method::PATCH, "").await?;
    let invalid = "display_name must be a label or null to clear it";
    let Json(input) = body.map_err(|_| validation(invalid))?;
    let label = display_name(input.display_name, invalid)?;
    let Path((org, ds)) = path;
    audit_response(
        crate::rename_dataset(
            &principal,
            &state,
            &org,
            &ds,
            label.as_deref(),
            audit.as_ref(),
        )
        .await,
        audit.as_ref(),
    )
    .await
}

async fn suspend(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let (principal, audit) =
        dataset_write(&web, &state, &path, &headers, Method::POST, "/suspend").await?;
    let Path((org, ds)) = path;
    audit_response(
        crate::transition_dataset(
            &principal,
            &state,
            &org,
            &ds,
            DatasetTransition::Suspend,
            audit.as_ref(),
        )
        .await,
        audit.as_ref(),
    )
    .await
}

async fn resume(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let (principal, audit) =
        dataset_write(&web, &state, &path, &headers, Method::POST, "/resume").await?;
    let Path((org, ds)) = path;
    audit_response(
        crate::transition_dataset(
            &principal,
            &state,
            &org,
            &ds,
            DatasetTransition::Resume,
            audit.as_ref(),
        )
        .await,
        audit.as_ref(),
    )
    .await
}
