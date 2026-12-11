//! Operator console routes authorized by the account behind the browser session.

use std::collections::HashMap;

use axum::extract::{Extension, Path, RawQuery, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use er_entities::erweb::{audit, org_credentials, orgs_registry, sessions::read::IdentityRow};
use er_entities::job::JobWire;
use er_ids::{IdFactory, UlidFactory};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::{Client, Transaction};

use super::{Workspace, identity, not_found, require_same_origin, session_hash};
use crate::web_session::{self, Refusal};
use crate::web_signup::StaffProvisioned;
use crate::{
    AppState, AuditIndexQuery, JobsGlobalQuery, OrgItem, OrgResources, OrgTransition, OrgView,
    ResourcesIn, pg,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/orgs", get(workspaces).post(provision))
        .route("/api/admin/orgs/{org}", get(workspace))
        .route("/api/admin/orgs/{org}/lifecycle", post(lifecycle))
        .route("/api/admin/orgs/{org}/resources", patch(resources))
        .route("/api/admin/orgs/{org}/register", post(register))
        .route("/api/admin/jobs", get(jobs))
        .route("/api/admin/audit", get(audit_feed))
}

fn require_staff(actor: &IdentityRow) -> Result<(), Refusal> {
    if actor.super_admin {
        Ok(())
    } else {
        Err(not_found())
    }
}

async fn read_connection(state: &AppState, headers: &HeaderMap) -> Result<Client, Refusal> {
    require_staff(&identity(state, headers).await?.actor)?;
    connection(state).await
}

async fn connection(state: &AppState) -> Result<Client, Refusal> {
    let dsn = state.dsn.as_deref().ok_or_else(control_unavailable)?;
    crate::connect_pg(dsn)
        .await
        .map_err(|_| control_unavailable())
}

async fn write_connection(
    state: &AppState,
    web: &Workspace,
    headers: &HeaderMap,
) -> Result<(Client, String), Refusal> {
    require_same_origin(web, headers)?;
    let session = session_hash(headers)?;
    Ok((connection(state).await?, session))
}

struct StaffActor {
    account: IdentityRow,
    control_plane_actor: String,
    traceparent: Option<String>,
}

impl StaffActor {
    async fn begin<'a>(
        client: &'a mut Client,
        session: &str,
        headers: &HeaderMap,
    ) -> Result<(Transaction<'a>, Self), Refusal> {
        let tx = client.transaction().await?;
        let account = web_session::resolve(&tx, session)
            .await?
            .ok_or_else(web_session::signed_out)?;
        require_staff(&account)?;
        let actor = Self {
            control_plane_actor: format!("user:{}", account.email),
            account,
            traceparent: crate::forwarded_traceparent_header(headers),
        };
        tx.execute(
            "SELECT set_config('er.actor', $1, true)",
            &[&actor.control_plane_actor],
        )
        .await?;
        Ok((tx, actor))
    }

    async fn audit(
        &self,
        tx: &Transaction<'_>,
        org: &str,
        action: &str,
        detail: &Value,
    ) -> Result<(), Refusal> {
        let acting_role = self.account.acting_role.as_deref();
        let trace_id = self
            .traceparent
            .as_deref()
            .and_then(|s| s.split('-').nth(1));
        audit::create::web_event(
            tx,
            &UlidFactory.new_id().to_ascii_lowercase(),
            &self.account.user_id,
            Some(org),
            acting_role.unwrap_or("super_admin"),
            acting_role.is_some(),
            action,
            detail,
            trace_id,
            Some(&self.account.session_id),
        )
        .await?;
        Ok(())
    }
}

fn control_unavailable() -> Refusal {
    Refusal(
        StatusCode::BAD_GATEWAY,
        "internal",
        "the control plane is unreachable".into(),
    )
}

fn validation(message: String) -> Refusal {
    Refusal(StatusCode::UNPROCESSABLE_ENTITY, "validation", message)
}

fn query_value(query: &[(String, String)], key: &str) -> Option<String> {
    query
        .iter()
        .find_map(|(name, value)| (name == key).then(|| value.clone()))
}

#[derive(Serialize)]
struct StaffWorkspace<T> {
    #[serde(flatten)]
    workspace: T,
    registered: bool,
    display_name: String,
    has_credentials: bool,
}

async fn workspaces(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<StaffWorkspace<OrgItem>>>, Refusal> {
    let client = read_connection(&state, &headers).await?;
    let (orgs, states, credentials) = tokio::try_join!(
        pg::list_orgs(&client),
        orgs_registry::read::operator_states(&client),
        org_credentials::read::operator_counts(&client),
    )?;
    let mut registration = states
        .into_iter()
        .map(|row| (row.org, row.display_name))
        .collect::<HashMap<_, _>>();
    let mut credentials = credentials
        .into_iter()
        .map(|row| (row.org, row.credential_count.unwrap_or_default()))
        .collect::<HashMap<_, _>>();
    let mut workspaces = Vec::with_capacity(orgs.len());
    for org in orgs {
        let display_name = registration.remove(&org.name);
        workspaces.push(StaffWorkspace {
            registered: display_name.is_some(),
            display_name: display_name.unwrap_or_else(|| org.name.clone()),
            has_credentials: credentials.remove(&org.name).unwrap_or_default() > 0,
            workspace: org.into(),
        });
    }
    Ok(Json(workspaces))
}

async fn workspace(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Result<Json<StaffWorkspace<OrgView>>, Refusal> {
    let client = read_connection(&state, &headers).await?;
    if !crate::valid_org_name(&org) {
        return Err(not_found());
    }
    let (row, registry, credentials) = tokio::try_join!(
        er_entities::org::read::by_name(&client, &org),
        orgs_registry::read::operator_display_name(&client, &org),
        org_credentials::read::count_for_org(&client, &org),
    )?;
    let row = row.into_iter().next().ok_or_else(not_found)?;
    let display_name = registry.into_iter().next().map(|entry| entry.display_name);
    Ok(Json(StaffWorkspace {
        registered: display_name.is_some(),
        display_name: display_name.unwrap_or_else(|| org.clone()),
        has_credentials: credentials.first().and_then(|row| row.n) == Some(3),
        workspace: OrgView::from(pg::OrgDetail::from(row)),
    }))
}

#[derive(Serialize)]
struct StaffJob {
    #[serde(flatten)]
    job: JobWire,
    org: String,
}

async fn jobs(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Json<Vec<StaffJob>>, Refusal> {
    let client = read_connection(&state, &headers).await?;
    let query: Vec<(String, String)> =
        serde_urlencoded::from_str(query.as_deref().unwrap_or_default()).unwrap_or_default();
    let params = JobsGlobalQuery {
        org: query_value(&query, "org"),
        state: query_value(&query, "state"),
        limit: query_value(&query, "limit"),
    };
    if let Some(detail) = params.invalid_state() {
        return Err(validation(detail));
    }
    let (jobs, orgs) = tokio::try_join!(
        crate::select_operator_jobs(&client, &params),
        pg::list_orgs(&client),
    )?;
    let names = orgs
        .iter()
        .map(|org| (org.id.as_str(), org.name.as_str()))
        .collect::<HashMap<_, _>>();
    Ok(Json(
        jobs.iter()
            .map(|job| StaffJob {
                org: names
                    .get(job.org_id.as_str())
                    .copied()
                    .unwrap_or(&job.org_id)
                    .to_owned(),
                job: job.into(),
            })
            .collect(),
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserAudit {
    id: String,
    at: String,
    user_id: String,
    acting_org: Option<String>,
    acting_role: String,
    impersonating: bool,
    action: String,
    detail: Value,
    trace_id: Option<String>,
    session_id: Option<String>,
}

impl From<audit::read::OperatorRecentRow> for BrowserAudit {
    fn from(entry: audit::read::OperatorRecentRow) -> Self {
        Self {
            id: entry.id,
            at: entry
                .at
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            user_id: entry.user_id,
            acting_org: entry.acting_org,
            acting_role: entry.acting_role,
            impersonating: entry.impersonating,
            action: entry.action,
            detail: entry.detail,
            trace_id: entry.trace_id,
            session_id: entry.session_id,
        }
    }
}

#[derive(Serialize)]
struct StaffAuditFeed {
    control_plane: Vec<pg::AuditEntry>,
    app: Vec<BrowserAudit>,
}

async fn audit_feed(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Json<StaffAuditFeed>, Refusal> {
    let client = read_connection(&state, &headers).await?;
    let query: Vec<(String, String)> =
        serde_urlencoded::from_str(query.as_deref().unwrap_or_default()).unwrap_or_default();
    let org = query_value(&query, "org").filter(|org| !org.is_empty());
    let filters = AuditIndexQuery {
        limit: Some(query_value(&query, "limit").unwrap_or_else(|| "100".to_owned())),
        ..Default::default()
    };
    let control_plane = crate::audit_feed(&client, org.as_deref(), &filters)
        .await
        .map_err(|_| control_unavailable())?;
    let app = audit::read::operator_recent(&client).await?;
    Ok(Json(StaffAuditFeed {
        control_plane,
        app: app.into_iter().map(BrowserAudit::from).collect(),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum LifecycleAction {
    Suspend,
    Resume,
}

#[derive(Deserialize)]
struct LifecycleRequest {
    action: LifecycleAction,
}

async fn lifecycle(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    headers: HeaderMap,
    body: Result<Json<LifecycleRequest>, JsonRejection>,
) -> Result<Json<Value>, Refusal> {
    let (mut client, session) = write_connection(&state, &web, &headers).await?;
    let (tx, actor) = StaffActor::begin(&mut client, &session, &headers).await?;
    if !crate::valid_org_name(&org) {
        return Err(not_found());
    }
    let Json(body) = body.map_err(|_| validation("action must be suspend | resume".into()))?;
    let (action, new_state, old_state, refusal) = match body.action {
        LifecycleAction::Suspend => (
            "org.suspend",
            "suspended",
            "active",
            format!("org '{org}' is not active; only active orgs suspend"),
        ),
        LifecycleAction::Resume => (
            "org.resume",
            "active",
            "suspended",
            format!("org '{org}' is not suspended; nothing to resume"),
        ),
    };
    match crate::apply_org_transition(&tx, &actor.control_plane_actor, &org, new_state, old_state)
        .await?
    {
        OrgTransition::Changed => {
            actor.audit(&tx, &org, action, &json!({})).await?;
            tx.commit().await?;
            Ok(Json(json!({"name": org, "state": new_state})))
        }
        OrgTransition::Missing => Err(not_found()),
        OrgTransition::Conflict => Err(Refusal(StatusCode::BAD_GATEWAY, "internal", refusal)),
    }
}

fn valid_memory(value: &str) -> bool {
    value
        .strip_suffix("MB")
        .or_else(|| value.strip_suffix("GB"))
        .is_some_and(|digits| {
            digits.starts_with(['1', '2', '3', '4', '5', '6', '7', '8', '9'])
                && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn resource_input(value: &Value) -> Result<ResourcesIn, Refusal> {
    let body = value
        .as_object()
        .ok_or_else(|| validation("invalid body".into()))?;
    let duckdb_threads = body
        .get("duckdb_threads")
        .map(|value| {
            value
                .as_f64()
                .filter(|value| (1.0..=32.0).contains(value) && value.fract() == 0.0)
                .map(|value| value as i64)
                .ok_or_else(|| validation("duckdb_threads must be an integer from 1 to 32".into()))
        })
        .transpose()?;
    let duckdb_memory_limit = body
        .get("duckdb_memory_limit")
        .map(|value| {
            value
                .as_str()
                .filter(|value| valid_memory(value))
                .map(str::to_owned)
                .ok_or_else(|| validation("duckdb_memory_limit must look like 6GB or 512MB".into()))
        })
        .transpose()?;
    if duckdb_threads.is_none() && duckdb_memory_limit.is_none() {
        return Err(validation(
            "provide duckdb_threads and/or duckdb_memory_limit".into(),
        ));
    }
    Ok(ResourcesIn {
        duckdb_threads,
        duckdb_memory_limit,
    })
}

async fn resources(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<OrgResources>, Refusal> {
    let (mut client, session) = write_connection(&state, &web, &headers).await?;
    let (tx, actor) = StaffActor::begin(&mut client, &session, &headers).await?;
    if !crate::valid_org_name(&org) {
        return Err(not_found());
    }
    let Json(value) = body.map_err(|_| validation("invalid body".into()))?;
    let input = resource_input(&value)?;
    let applied = crate::apply_org_resources(&tx, &org, &input.patch())
        .await
        .map_err(|_| control_unavailable())?
        .ok_or_else(not_found)?;
    let mut detail = serde_json::Map::new();
    if let Some(value) = input.duckdb_threads {
        detail.insert("duckdb_threads".into(), json!(value));
    }
    if let Some(value) = input.duckdb_memory_limit {
        detail.insert("duckdb_memory_limit".into(), json!(value));
    }
    actor
        .audit(&tx, &org, "org.resources", &Value::Object(detail))
        .await?;
    tx.commit().await?;
    Ok(Json(applied))
}

async fn lock_workspace(tx: &Transaction<'_>, org: &str) -> Result<(), Refusal> {
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext('erweb.staff.workspace'), hashtext($1))",
        &[&org],
    )
    .await?;
    Ok(())
}

async fn register(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    let (mut client, session) = write_connection(&state, &web, &headers).await?;
    let (tx, actor) = StaffActor::begin(&mut client, &session, &headers).await?;
    if !crate::valid_org_name(&org) {
        return Err(not_found());
    }
    lock_workspace(&tx, &org).await?;
    let row = er_entities::org::read::by_name(&tx, &org)
        .await?
        .into_iter()
        .next()
        .ok_or_else(not_found)?;
    let issued = crate::web_signup::ensure_service_keys(
        &state,
        &tx,
        &row.id,
        &org,
        &actor.control_plane_actor,
    )
    .await?;
    let registered =
        orgs_registry::create::staff_registered(&tx, &org, &org, &actor.account.user_id, None)
            .await?;
    if issued || registered > 0 {
        actor.audit(&tx, &org, "org.register", &json!({})).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"registered": true})))
}

async fn provision(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<StaffProvisioned>), Refusal> {
    let (mut client, session) = write_connection(&state, &web, &headers).await?;
    let (tx, actor) = StaffActor::begin(&mut client, &session, &headers).await?;
    let Json(body) = body.map_err(|_| validation("invalid name".into()))?;
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| crate::valid_org_name(name))
        .ok_or_else(|| validation("lowercase letters, digits, - and _ only".into()))?;
    let display_name = match body.get("display_name") {
        Some(value) => value
            .as_str()
            .filter(|value| (1..=200).contains(&value.encode_utf16().count()))
            .ok_or_else(|| validation("display_name must be 1 to 200 characters".into()))?,
        None => name,
    };
    lock_workspace(&tx, name).await?;
    let (receipt, changed) = crate::web_signup::staff_provision(
        &state,
        &tx,
        name,
        display_name,
        &actor.account.user_id,
        actor.control_plane_actor.clone(),
        actor.traceparent.clone(),
    )
    .await
    .map_err(|error| match error.0 {
        StatusCode::CONFLICT | StatusCode::SERVICE_UNAVAILABLE => {
            Refusal(StatusCode::BAD_GATEWAY, "internal", error.2)
        }
        _ => error,
    })?;
    if changed {
        actor
            .audit(
                &tx,
                name,
                "org.provision",
                &json!({"job_id": receipt.job_id}),
            )
            .await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(receipt)))
}
