//! Browser entry points for the shared dataset registry and provisioning job.

use axum::body::to_bytes;
use axum::extract::{Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::{Workspace, browser_read, dataset_principal, identity, require_same_origin};
use crate::web_session::Refusal;
use crate::{AppState, DatasetIn, DatasetPatch, Principal, Role};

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
    let principal = identity(&state, &headers)
        .await?
        .tenant_principal(&path, &headers)?;
    let principal = require_admin(principal, &path)?;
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
    write_response(
        crate::create_dataset_with_access(principal, state.0, path.0, shared, sample).await,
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

pub(super) async fn dataset_writer(
    web: &Workspace,
    state: &AppState,
    path: &(String, String),
    headers: &HeaderMap,
) -> Result<Principal, Refusal> {
    require_same_origin(web, headers)?;
    require_admin(dataset_principal(state, path, headers).await?, &path.0)
}

async fn rename(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<Rename>, JsonRejection>,
) -> Result<Response, Refusal> {
    let principal = dataset_writer(&web, &state, &path, &headers).await?;
    let invalid = "display_name must be a label or null to clear it";
    let Json(input) = body.map_err(|_| validation(invalid))?;
    let changes = DatasetPatch {
        display_name: display_name(input.display_name, invalid)?,
    };
    write_response(
        crate::update_dataset(principal, state, path, Json(changes))
            .await
            .into_response(),
    )
    .await
}

async fn suspend(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_writer(&web, &state, &path, &headers).await?;
    write_response(
        crate::suspend_dataset(principal, state, path)
            .await
            .into_response(),
    )
    .await
}

async fn resume(
    state: State<AppState>,
    Extension(web): Extension<Workspace>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_writer(&web, &state, &path, &headers).await?;
    write_response(
        crate::resume_dataset(principal, state, path)
            .await
            .into_response(),
    )
    .await
}

pub(super) async fn write_response(response: Response) -> Result<Response, Refusal> {
    let status = response.status();
    if !matches!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY | StatusCode::CONFLICT
    ) {
        return browser_read(response);
    }
    let detail = match to_bytes(response.into_body(), 8192).await {
        Ok(body) => serde_json::from_slice::<Value>(&body).ok(),
        Err(_) => None,
    };
    let message = detail
        .as_ref()
        .and_then(|value| value["detail"].as_str())
        .unwrap_or("the dataset operation was refused");
    let code = if status == StatusCode::UNPROCESSABLE_ENTITY {
        "validation"
    } else if message.starts_with("Idempotency-Key") {
        "conflict"
    } else if message.contains("dataset") {
        "dataset_not_active"
    } else {
        "org_not_active"
    };
    Err(Refusal(status, code, message.into()))
}
