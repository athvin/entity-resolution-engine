//! Signed browser writes for the workspace's tag vocabulary.

use axum::body::Bytes;
use axum::extract::{Extension, Path, State, rejection::BytesRejection};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::{
    Router,
    routing::{delete, post},
};
use serde::Deserialize;

use super::record_corrections::{correction_response, parse};
use super::{Workspace, identity, not_found, require_same_origin};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{
    AppState, Principal, Role, TagApplyIn, TagIn, create_tag_action, retire_tag_action,
    tag_application,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/orgs/{org}/tags", post(create))
        .route("/api/orgs/{org}/tags/{tag}", delete(retire))
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/tags/create-and-apply",
            post(create_and_apply),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/tags/{tag}/apply",
            post(apply).layer(Extension(true)),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/tags/{tag}/unapply",
            post(apply).layer(Extension(false)),
        )
}

#[derive(Deserialize)]
struct CreateInput {
    name: String,
    description: Option<String>,
    apply_min_role: Option<String>,
}

#[derive(Deserialize)]
struct ApplyInput {
    subject_type: String,
    subject_id: String,
}

impl ApplyInput {
    fn into_tag(self) -> Result<TagApplyIn, Refusal> {
        let subject_id = self.subject_id.trim();
        if subject_id.is_empty() || subject_id.encode_utf16().count() > 200 {
            return Err(Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "subject_type of entity or review, and a subject_id".into(),
            ));
        }
        Ok(TagApplyIn {
            subject_type: self.subject_type,
            subject_id: subject_id.to_owned(),
        })
    }
}

#[derive(Deserialize)]
struct CreateAndApplyInput {
    name: String,
    #[serde(flatten)]
    subject: ApplyInput,
}

async fn write_access(
    state: &AppState,
    web: &Workspace,
    headers: &HeaderMap,
    org: &str,
    minimum_role: Role,
    method: Method,
    path: String,
) -> Result<(Principal, Option<ImpersonatedMutation>), Refusal> {
    require_same_origin(web, headers)?;
    let identity = identity(state, headers).await?;
    let principal = identity.tenant_principal(org, headers)?;
    crate::guard(&principal, org, minimum_role).map_err(|_| {
        Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            format!("requires the {} role in {org}", minimum_role.as_str()),
        )
    })?;
    let audit = ImpersonatedMutation::for_workspace(&identity.actor, org, method, path, headers);
    Ok((principal, audit))
}

async fn create(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = write_access(
        &state,
        &web,
        &headers,
        &org,
        Role::Steward,
        Method::POST,
        format!("/v1/orgs/{org}/tags"),
    )
    .await?;
    let input: CreateInput = parse(body, "a tag name of 1 to 100 characters is required")?;
    if input
        .description
        .as_ref()
        .is_some_and(|description| description.encode_utf16().count() > 1000)
    {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "description is at most 1000 characters".into(),
        ));
    }
    let body = TagIn {
        name: input.name,
        description: input.description,
        apply_min_role: input.apply_min_role,
    };
    created(create_tag_action(principal, state, org, body, None, audit.as_ref()).await).await
}

async fn create_and_apply(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let (principal, audit) = write_access(
        &state,
        &web,
        &headers,
        &org,
        Role::Steward,
        Method::POST,
        format!("/app-api/orgs/{org}/datasets/{ds}/tags/create-and-apply"),
    )
    .await?;
    if !crate::valid_org_name(&ds) {
        return Err(not_found());
    }
    let input: CreateAndApplyInput = parse(body, "a tag name and subject are required")?;
    let tag = TagIn {
        name: input.name,
        description: None,
        apply_min_role: None,
    };
    let subject = input.subject.into_tag()?;
    created(
        create_tag_action(
            principal,
            state,
            org,
            tag,
            Some((&ds, subject)),
            audit.as_ref(),
        )
        .await,
    )
    .await
}

async fn created(response: Response) -> Result<Response, Refusal> {
    let mut response = correction_response(response).await?;
    *response.status_mut() = StatusCode::CREATED;
    Ok(response)
}

async fn retire(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, tag)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let (principal, audit) = write_access(
        &state,
        &web,
        &headers,
        &org,
        Role::Admin,
        Method::DELETE,
        format!("/v1/orgs/{org}/tags/{tag}"),
    )
    .await?;
    correction_response(retire_tag_action(principal, state, org, tag, audit.as_ref()).await).await
}

async fn apply(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Extension(apply): Extension<bool>,
    Path((org, ds, tag)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refusal> {
    let verb = if apply { "apply" } else { "unapply" };
    let (principal, audit) = write_access(
        &state,
        &web,
        &headers,
        &org,
        Role::Steward,
        Method::POST,
        format!("/v1/orgs/{org}/datasets/{ds}/tags/{tag}/{verb}"),
    )
    .await?;
    if !crate::valid_org_name(&ds) {
        return Err(not_found());
    }
    let message = "subject_type of entity or review, and a subject_id";
    let input: ApplyInput = parse(body, message)?;
    let body = input.into_tag()?;
    correction_response(
        tag_application(
            principal,
            state,
            (org, ds, tag),
            body,
            apply,
            audit.as_ref(),
        )
        .await,
    )
    .await
}
