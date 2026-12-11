//! Record corrections from the signed Results documents.

use axum::body::{Bytes, to_bytes};
use axum::extract::{Extension, Path, State, rejection::BytesRejection};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use super::{Workspace, dataset_access, not_found, require_same_origin};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{
    AppState, EnrichSuggestionOut, MassUpdateIn, RecordCorrectionOrigin, Role, SuppressIn,
    UnmatchRecordIn, VerifyIn, delete_record_action, enrich_record, mass_update_action,
    record_overlay_action, record_verify_action, unmatch_record_action,
};

const ROOT: &str = "/api/orgs/{org}/datasets/{ds}/records";

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            &format!("{ROOT}/suppress"),
            post(overlay).layer(Extension("suppress")),
        )
        .route(
            &format!("{ROOT}/unsuppress"),
            post(overlay).layer(Extension("unsuppress")),
        )
        .route(
            &format!("{ROOT}/protect"),
            post(overlay).layer(Extension("protect")),
        )
        .route(
            &format!("{ROOT}/unprotect"),
            post(overlay).layer(Extension("unprotect")),
        )
        .route(
            &format!("{ROOT}/delete"),
            post(overlay).layer(Extension("delete")),
        )
        .route(
            &format!("{ROOT}/undelete"),
            post(overlay).layer(Extension("undelete")),
        )
        .route(
            &format!("{ROOT}/verify"),
            post(verify).layer(Extension("verify")),
        )
        .route(
            &format!("{ROOT}/unverify"),
            post(verify).layer(Extension("unverify")),
        )
        .route(&format!("{ROOT}/unmatch"), post(unmatch))
        .route("/api/orgs/{org}/datasets/{ds}/mass-update", post(mass_edit))
        .route("/api/orgs/{org}/datasets/{ds}/enrich", post(enrich))
}

#[derive(Deserialize)]
struct RecordKey {
    record_key: String,
}

#[derive(Deserialize)]
struct RecordSelection {
    #[serde(default, deserialize_with = "optional")]
    record_key: Option<String>,
    #[serde(default)]
    record_keys: Vec<String>,
}

#[derive(Deserialize)]
struct VerifySelection {
    #[serde(flatten)]
    records: RecordSelection,
    #[serde(default, deserialize_with = "optional")]
    attribute: Option<String>,
}

fn optional<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    value: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(value).map(Some)
}

pub(super) fn parse<T: DeserializeOwned>(
    bytes: Result<Bytes, BytesRejection>,
    message: &'static str,
) -> Result<T, Refusal> {
    let bytes = bytes.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Refusal(
                error.status(),
                "payload_too_large",
                "record correction is too large".into(),
            )
        } else {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                message.into(),
            )
        }
    })?;
    serde_json::from_slice(&bytes).map_err(|_| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            message.into(),
        )
    })
}

impl RecordSelection {
    fn into_apply_input(self) -> Result<SuppressIn, Refusal> {
        if (self.record_key.is_none() && self.record_keys.is_empty())
            || self.record_key.as_ref().is_some_and(String::is_empty)
            || self.record_keys.iter().any(String::is_empty)
        {
            return Err(Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "record_key or record_keys is required".into(),
            ));
        }
        Ok(SuppressIn {
            record_key: self.record_key,
            record_keys: self.record_keys,
            apply_now: true,
        })
    }
}

fn single_key(body: Result<Bytes, BytesRejection>) -> Result<String, Refusal> {
    let input: RecordKey = parse(body, "record_key is required")?;
    if input.record_key.is_empty() {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "record_key is required".into(),
        ));
    }
    Ok(input.record_key)
}

async fn access(
    state: &AppState,
    web: &Workspace,
    dataset: &(String, String),
    headers: &HeaderMap,
    suffix: &str,
) -> Result<(crate::Principal, Option<ImpersonatedMutation>), Refusal> {
    require_same_origin(web, headers)?;
    let (identity, principal) = dataset_access(state, dataset, headers).await?;
    let (org, ds) = dataset;
    crate::guard(&principal, org, Role::Steward).map_err(|failure| {
        if failure.into_response().status() == StatusCode::NOT_FOUND {
            not_found()
        } else {
            Refusal(
                StatusCode::FORBIDDEN,
                "forbidden",
                format!("requires the steward role in {org}"),
            )
        }
    })?;
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        org,
        Method::POST,
        format!("/v1/orgs/{org}/datasets/{ds}{suffix}"),
        headers,
    );
    Ok((principal, audit))
}

async fn overlay(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Extension(action): Extension<&'static str>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = access(
        &state,
        &web,
        &dataset,
        &headers,
        &format!("/records/{action}"),
    )
    .await?;
    let input = if matches!(action, "unsuppress" | "unprotect") {
        SuppressIn {
            record_key: Some(single_key(body)?),
            record_keys: Vec::new(),
            apply_now: true,
        }
    } else {
        parse::<RecordSelection>(body, "record_key or record_keys is required")?
            .into_apply_input()?
    };
    let origin = RecordCorrectionOrigin::Browser(audit.as_ref());
    let (org, ds) = dataset;
    let response = if action == "delete" {
        delete_record_action(principal, state, org, ds, input, origin).await
    } else {
        let overlay = match action {
            "suppress" => ("suppress", false),
            "unsuppress" => ("suppress", true),
            "protect" => ("protect", false),
            "unprotect" => ("protect", true),
            "undelete" => ("delete", true),
            _ => return Err(not_found()),
        };
        record_overlay_action(principal, state, org, ds, input, overlay, origin).await
    };
    correction_response(response).await
}

async fn verify(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Extension(action): Extension<&'static str>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = access(
        &state,
        &web,
        &dataset,
        &headers,
        &format!("/records/{action}"),
    )
    .await?;
    let input: VerifySelection = parse(body, "record_key or record_keys is required")?;
    if input.attribute.as_ref().is_some_and(String::is_empty) {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "record_key or record_keys is required".into(),
        ));
    }
    let records = input.records.into_apply_input()?;
    let body = VerifyIn {
        record_key: records.record_key,
        record_keys: records.record_keys,
        apply_now: true,
        attribute: input.attribute,
    };
    let (org, ds) = dataset;
    let response = record_verify_action(
        principal,
        state,
        org,
        ds,
        body,
        action == "unverify",
        RecordCorrectionOrigin::Browser(audit.as_ref()),
    )
    .await;
    correction_response(response).await
}

async fn unmatch(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = access(&state, &web, &dataset, &headers, "/records/unmatch").await?;
    let body = UnmatchRecordIn {
        record_key: single_key(body)?,
        apply_now: true,
    };
    let response = unmatch_record_action(
        principal,
        state,
        dataset,
        body,
        RecordCorrectionOrigin::Browser(audit.as_ref()),
    )
    .await;
    correction_response(response).await
}

async fn mass_edit(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = access(&state, &web, &dataset, &headers, "/mass-update").await?;
    let body = parse::<MassUpdateIn>(
        body,
        "items[{entity_id, attribute, value?|clear?}] required",
    )?;
    let result = mass_update_action(
        principal,
        state,
        dataset,
        body,
        RecordCorrectionOrigin::Browser(audit.as_ref()),
    )
    .await;
    correction_response(result).await
}

#[derive(Deserialize)]
struct EnrichIn {
    entity_id: String,
}

#[derive(serde::Serialize)]
struct EnrichResponse {
    suggestions: Vec<EnrichSuggestionOut>,
    refused: bool,
}

async fn enrich(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<EnrichResponse>, Refusal> {
    require_same_origin(&web, &headers)?;
    let (identity, principal) = dataset_access(&state, &dataset, &headers).await?;
    let (org, ds) = &dataset;
    crate::guard(&principal, org, Role::Steward).map_err(|_| {
        Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "a steward role is required".into(),
        )
    })?;
    let input = parse::<EnrichIn>(body, "entity_id is required")?;
    if input.entity_id.is_empty() || matches!(input.entity_id.as_str(), "." | "..") {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "entity_id is required".into(),
        ));
    }
    let path = format!(
        "/v1/orgs/{org}/datasets/{ds}/golden-records/{}/enrich",
        input.entity_id
    );
    let audit =
        ImpersonatedMutation::for_workspace(&identity.actor, org, Method::POST, path, &headers);
    // The signed request never supplies a provider secret. Resolve the trusted
    // deployment and the saved workspace settings inside the shared operation.
    let result = match enrich_record(&state, (org, ds), input.entity_id, &HeaderMap::new()).await {
        Ok(result) => result,
        Err(error) if error.status() == StatusCode::CONFLICT => {
            return Err(Refusal(
                StatusCode::SERVICE_UNAVAILABLE,
                "internal",
                "enrichment is unavailable while workspace AI is off".into(),
            ));
        }
        Err(error) => return Err(correction_refusal(*error).await),
    };
    // Enrichment only calls the provider and records usage. Applying one of the
    // returned suggestions is a separate authorized field edit.
    if let Some(audit) = audit {
        let dsn = state.dsn.as_deref().ok_or_else(|| {
            Refusal(
                StatusCode::BAD_GATEWAY,
                "internal",
                "enrichment audit is unavailable".into(),
            )
        })?;
        let client = crate::connect_pg(dsn).await.map_err(|_| {
            Refusal(
                StatusCode::BAD_GATEWAY,
                "internal",
                "enrichment audit is unavailable".into(),
            )
        })?;
        audit.record(&client).await?;
        ImpersonatedMutation::log_success();
    }
    Ok(Json(EnrichResponse {
        suggestions: result.suggestions,
        refused: result.refused,
    }))
}

pub(super) async fn correction_response(mut response: Response) -> Result<Response, Refusal> {
    let status = response.status();
    if status.is_success() {
        *response.status_mut() = StatusCode::OK;
        return Ok(response);
    }
    Err(correction_refusal(response).await)
}

async fn correction_refusal(response: Response) -> Refusal {
    let status = response.status();
    let problem: Option<Value> = match to_bytes(response.into_body(), 8192).await {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(_) => None,
    };
    let detail = problem
        .as_ref()
        .and_then(|problem| problem["detail"].as_str());
    let (status, code) = match status {
        StatusCode::NOT_FOUND => return not_found(),
        StatusCode::FORBIDDEN => (status, "forbidden"),
        StatusCode::UNPROCESSABLE_ENTITY => (status, "validation"),
        StatusCode::SERVICE_UNAVAILABLE => (status, "lake_unavailable"),
        StatusCode::CONFLICT if detail.is_some_and(|detail| detail.contains("writer lock")) => {
            (status, "writer_locked")
        }
        StatusCode::CONFLICT if detail.is_some_and(|detail| detail.contains("dataset")) => {
            (status, "dataset_not_active")
        }
        StatusCode::CONFLICT => (status, "org_not_active"),
        _ => {
            return Refusal(
                StatusCode::BAD_GATEWAY,
                "internal",
                "the record correction could not be completed".into(),
            );
        }
    };
    Refusal(
        status,
        code,
        detail.unwrap_or("the record correction was refused").into(),
    )
}
