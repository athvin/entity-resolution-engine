//! A verified founder reserves a workspace and its provisioning in one transaction.
mod slug;

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::{Days, Utc};
use er_config::EntityType;
use er_entities::erweb::{
    audit, identities, invites, org_credentials, org_members, orgs_registry, sessions,
    user_onboarding, users,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Transaction};

use crate::{
    AppState, FREE_PLAN, FREE_PLAN_RECORDS, Starter, StarterSetupError, pg, provision,
    web_password,
    web_session::{self, Refusal},
    web_sso::{self, PendingIdentity},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/web/signup/workspace", post(register))
        .route("/internal/web/signup/status", post(status))
        .route("/internal/web/signup/resume", post(resume))
        .route("/internal/web/signup/retry", post(retry))
}

#[derive(Deserialize)]
struct Register {
    pending: Option<String>,
    input: Value,
}

#[derive(Deserialize)]
struct WorkspaceInput {
    display_name: String,
    entity_type: String,
    terms_accepted: bool,
    slug: Option<String>,
}

impl WorkspaceInput {
    fn parse(input: Value) -> Result<(Self, EntityType), Refusal> {
        let invalid = || {
            validation(
                "a workspace name of 2–60 characters, people or accounts, and the terms are required",
            )
        };
        let mut input: Self = serde_json::from_value(input).map_err(|_| invalid())?;
        input.display_name = input.display_name.trim().to_owned();
        let entity_type = provision::parse_entity_type(&input.entity_type).ok_or_else(invalid)?;
        if !input.terms_accepted
            || !(2..=60).contains(&input.display_name.encode_utf16().count())
            || input
                .slug
                .as_ref()
                .is_some_and(|slug| !(2..=48).contains(&slug.encode_utf16().count()))
        {
            return Err(invalid());
        }
        Ok((input, entity_type))
    }
}

pub(super) struct SignupFailure(Refusal, Option<Value>);

impl From<Refusal> for SignupFailure {
    fn from(refusal: Refusal) -> Self {
        Self(refusal, None)
    }
}

impl From<tokio_postgres::Error> for SignupFailure {
    fn from(error: tokio_postgres::Error) -> Self {
        Refusal::from(error).into()
    }
}

impl IntoResponse for SignupFailure {
    fn into_response(self) -> Response {
        let Self(Refusal(status, code, message), detail) = self;
        match detail {
            Some(detail) => (
                status,
                Json(json!({ "code": code, "message": message, "detail": detail })),
            )
                .into_response(),
            None => Refusal(status, code, message).into_response(),
        }
    }
}

fn id() -> String {
    use er_ids::{IdFactory, UlidFactory};
    UlidFactory.new_id().to_ascii_lowercase()
}

fn validation(message: &str) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        message.into(),
    )
}

fn conflict(message: &str) -> Refusal {
    Refusal(StatusCode::CONFLICT, "conflict", message.into())
}

fn account_conflict() -> Refusal {
    conflict(
        "this email has a password account — sign in with it, then link Google in Settings → Profile",
    )
}

fn unavailable() -> Refusal {
    Refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "internal",
        "workspace provisioning is temporarily unavailable".into(),
    )
}

async fn slug_taken(db: &impl GenericClient, org: &str) -> Result<bool, tokio_postgres::Error> {
    Ok(!er_entities::org::read::by_name(db, org).await?.is_empty()
        || !orgs_registry::read::by_slug(db, org).await?.is_empty())
}

async fn slug_refusal(
    db: &impl GenericClient,
    org: &str,
    address_is_usable: bool,
) -> Result<SignupFailure, tokio_postgres::Error> {
    let mut suggestion = None;
    if address_is_usable || slug::usable(&format!("{org}-2")) {
        for candidate in slug::alternatives(org) {
            if !slug_taken(db, &candidate).await? {
                suggestion = Some(candidate);
                break;
            }
        }
    }
    let refusal = if address_is_usable {
        conflict(&format!("\"{org}\" is taken"))
    } else {
        validation(&format!("\"{org}\" can't be a workspace address"))
    };
    Ok(SignupFailure(
        refusal,
        Some(json!({ "suggestion": suggestion })),
    ))
}

struct WorkspaceSetup<'a> {
    app: &'a AppState,
    tx: &'a Transaction<'a>,
    org: &'a str,
    actor: String,
    traceparent: Option<String>,
}

impl WorkspaceSetup<'_> {
    fn profile(&self) -> Result<&provision::Profile, Refusal> {
        self.app.provision.as_ref().ok_or_else(unavailable)
    }

    async fn reserve(&self, plan: &provision::Plan) -> Result<Option<String>, Refusal> {
        let org_id = er_ids::new_v7();
        match pg::reserve_provisioning_org(self.tx, &org_id, plan).await {
            Ok(true) => Ok(Some(org_id)),
            Ok(false) => Ok(None),
            Err(pg::EnvWriteError::Pg(e)) => Err(e.into()),
            Err(e) => {
                tracing::error!(error = %e, "workspace provisioning profile refused");
                Err(unavailable())
            }
        }
    }

    async fn set_actor(&self) -> Result<(), Refusal> {
        self.tx
            .execute("SELECT set_config('er.actor', $1, true)", &[&self.actor])
            .await?;
        Ok(())
    }

    fn starter(&self, entity_type: EntityType) -> Result<Starter, Refusal> {
        crate::starter_for(self.profile()?, entity_type).map_err(|response| {
            tracing::error!(
                status = %response.status(),
                entity_type = provision::entity_type_name(entity_type),
                "no usable workspace starter"
            );
            unavailable()
        })
    }

    async fn stage(&self, org_id: &str, starter: &Starter) -> Result<i64, Refusal> {
        let config = crate::stage_starter_version(self.tx, self.org, org_id, starter, &self.actor)
            .await
            .map_err(|error| match error {
                StarterSetupError::Database(e) => Refusal::from(e),
                _ => unavailable(),
            })?;
        if !config.already_published {
            pg::publish_config_version(
                self.tx,
                self.org,
                &config.dataset_id,
                config.version,
                Some("C"),
                true,
            )
            .await?;
        }
        Ok(config.version)
    }

    async fn finish(
        &self,
        org_id: &str,
        user: &str,
        email: &str,
        entity_type: EntityType,
        already_active: bool,
    ) -> Result<(), Refusal> {
        ensure_service_keys(self.app, self.tx, org_id, self.org, &self.actor).await?;
        org_members::create::founder_admin(self.tx, user, self.org, email).await?;
        user_onboarding::create::founder(self.tx, user, self.org).await?;
        er_entities::org::update::set_record_allowance(
            self.tx,
            Some(FREE_PLAN_RECORDS),
            Some(FREE_PLAN),
            self.org,
        )
        .await?;

        // The shipped worker creates the workspace files and lake. The job
        // becomes visible only when the founder and the workspace commit.
        let job = if already_active {
            crate::latest_provision_job(self.tx, org_id).await?
        } else {
            Some(
                crate::queue_provision(
                    self.tx,
                    org_id,
                    self.org,
                    pg::Provenance {
                        created_by: Some(&self.actor),
                        trace_context: self.traceparent.as_deref(),
                    },
                )
                .await?,
            )
        };
        let job_id = job.as_ref().map(|job| job.id.as_str());
        orgs_registry::update::provision_ready(self.tx, self.org, job_id).await?;
        pg::audit(
            self.tx,
            &self.actor,
            Some(self.org),
            None,
            "org.provision",
            &json!({ "job_id": job_id, "entity_type": provision::entity_type_name(entity_type) }),
        )
        .await?;
        Ok(())
    }
}

#[derive(serde::Serialize)]
pub(super) struct StaffProvisioned {
    name: String,
    tenant: Option<String>,
    state: String,
    config_version: Option<i64>,
    pub(super) job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    admin_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    admin_key_id: Option<String>,
}

pub(super) async fn staff_provision(
    app: &AppState,
    tx: &Transaction<'_>,
    org: &str,
    display_name: &str,
    user_id: &str,
    actor: String,
    traceparent: Option<String>,
) -> Result<(StaffProvisioned, bool), Refusal> {
    let setup = WorkspaceSetup {
        app,
        tx,
        org,
        actor,
        traceparent,
    };
    let entity_type = EntityType::Person;
    let plan = setup.profile()?.plan_as(org, entity_type);
    let starter = setup.starter(entity_type)?;
    let inserted = setup.reserve(&plan).await?.is_some();
    let row = er_entities::org::read::by_name(tx, org)
        .await?
        .into_iter()
        .next()
        .ok_or_else(unavailable)?;
    let dataset = er_entities::dataset::read::by_org_and_name(tx, &row.id, "default")
        .await?
        .into_iter()
        .next();
    if let Some(dataset) = dataset.as_ref()
        && dataset.entity_type != "person"
    {
        return Err(conflict("this workspace has an account dataset"));
    }
    let previous = crate::latest_provision_job(tx, &row.id)
        .await?
        .map(|job| job.id);
    let (job_id, config_version) = match row.state.as_str() {
        "active" => (
            previous.clone(),
            dataset
                .and_then(|dataset| dataset.active_config_version)
                .or(row.active_config_version),
        ),
        "provisioning" => {
            let version = setup.stage(&row.id, &starter).await?;
            let job = crate::queue_provision(
                tx,
                &row.id,
                org,
                pg::Provenance {
                    created_by: Some(&setup.actor),
                    trace_context: setup.traceparent.as_deref(),
                },
            )
            .await?;
            (Some(job.id), Some(version))
        }
        state => {
            return Err(conflict(&format!(
                "org '{org}' is {state}; it cannot be provisioned again"
            )));
        }
    };
    let issued = ensure_service_keys(app, tx, &row.id, org, &setup.actor).await?;
    let registered =
        orgs_registry::create::staff_registered(tx, org, display_name, user_id, job_id.as_deref())
            .await?;
    let (admin_key_id, admin_key) = if row.state == "provisioning" && previous.is_none() {
        let (id, key) = pg::issue_key(tx, &row.id, "admin").await?;
        (Some(id), Some(key))
    } else {
        (None, None)
    };
    let changed = inserted || issued || registered > 0 || previous != job_id;
    if changed {
        pg::audit(
            tx,
            &setup.actor,
            Some(org),
            None,
            "org.provision",
            &json!({ "job_id": job_id, "entity_type": "person" }),
        )
        .await?;
    }
    Ok((
        StaffProvisioned {
            name: org.to_owned(),
            tenant: plan.tenant,
            config_version,
            state: row.state,
            job_id,
            admin_key,
            admin_key_id,
        },
        changed,
    ))
}

pub(super) async fn ensure_service_keys(
    app: &AppState,
    tx: &Transaction<'_>,
    org_id: &str,
    org: &str,
    actor: &str,
) -> Result<bool, Refusal> {
    let stored = org_credentials::read::roles(tx, org).await?;
    let vault = app.web_vault.as_ref().ok_or_else(unavailable)?;
    let mut issued = false;
    for role in ["viewer", "steward", "admin"] {
        if stored.iter().any(|key| key.role == role) {
            continue;
        }
        let (key_id, key) = pg::issue_key(tx, org_id, role).await?;
        let (ciphertext, nonce) = vault
            .seal_service_key(org, role, key)
            .ok_or_else(unavailable)?;
        org_credentials::create::sealed(tx, org, role, &key_id, &ciphertext, &nonce).await?;
        pg::audit(
            tx,
            actor,
            Some(org),
            None,
            "key.issue",
            &json!({ "key_id": key_id, "role": role }),
        )
        .await?;
        issued = true;
    }
    Ok(issued)
}

fn trace_id(traceparent: Option<&str>) -> Option<&str> {
    traceparent.and_then(|header| header.split('-').nth(1))
}

async fn issue_session(tx: &Transaction<'_>, user: &str) -> Result<(String, String), Refusal> {
    let session = id();
    let token = pg::random_token(32);
    sessions::create::login(tx, &session, user, &pg::hash_secret(&token), false).await?;
    Ok((session, token))
}

async fn recover_founder(
    tx: &Transaction<'_>,
    identity: &PendingIdentity,
    registry_owner: Option<&str>,
) -> Result<String, Refusal> {
    let refused = || conflict("you already have a workspace — sign in to reach it");
    let Some(user) = registry_owner else {
        return Err(refused());
    };
    web_password::lock_account(tx, user).await?;
    let owner = identities::read::owner(tx, &identity.provider, &identity.sub)
        .await?
        .into_iter()
        .next()
        .filter(|owner| owner.user_id == user)
        .ok_or_else(refused)?;
    let account = users::read::signin_account(tx, &owner.user_id)
        .await?
        .into_iter()
        .next()
        .filter(|account| !account.disabled && !account.is_super_admin)
        .ok_or_else(refused)?;
    let (_, token) = issue_session(tx, &account.id).await?;
    Ok(token)
}

async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<Register>, JsonRejection>,
) -> Result<Response, SignupFailure> {
    let input = body.ok().map(|Json(input)| input);
    let (pending, input) = input.map_or((None, None), |input| (input.pending, Some(input.input)));
    let (org, token) = register_workspace(&state, &headers, pending.as_deref(), input).await?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "org": org, "state": "provisioning", "session_token": token })),
    )
        .into_response())
}

pub(super) async fn register_workspace(
    state: &AppState,
    headers: &HeaderMap,
    pending: Option<&str>,
    input: Option<Value>,
) -> Result<(String, String), SignupFailure> {
    let google = state
        .google_sso
        .as_ref()
        .filter(|_| {
            state
                .pending_signin
                .as_ref()
                .is_some_and(|setting| setting.can_found)
        })
        .ok_or_else(|| Refusal(StatusCode::NOT_FOUND, "not_found", "not found".into()))?;
    let input = input.ok_or_else(|| validation("workspace details are required"))?;
    let identity = PendingIdentity::read(state, pending)?;
    let (input, entity_type) = WorkspaceInput::parse(input)?;
    if google.staff_claims(&identity.email, identity.hd.as_deref()) {
        return Err(Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "staff accounts do not found workspaces".into(),
        )
        .into());
    }
    let traceparent = crate::forwarded_traceparent_header(headers);
    let mut db = web_session::store(state).await?;
    let tx = db.transaction().await?;
    web_sso::lock_subject(&tx, &identity.sub).await?;
    if let Some(existing) = orgs_registry::read::founded_workspace(&tx, &identity.sub)
        .await?
        .into_iter()
        .next()
    {
        let token =
            recover_founder(&tx, &identity, existing.provisioned_by_user.as_deref()).await?;
        tx.commit().await?;
        return Ok((existing.org, token));
    }
    if invites::read::offers(&tx, &identity.email, None)
        .await?
        .iter()
        .any(|offer| offer.expires_at > Utc::now())
    {
        return Err(SignupFailure(
            conflict("an invitation is waiting for you — join your team"),
            Some(json!({ "redirect": "/join" })),
        ));
    }
    if !users::read::id_by_email(&tx, &identity.email)
        .await?
        .is_empty()
    {
        return Err(account_conflict().into());
    }
    // Serialize the read and reservation across API replicas so simultaneous
    // founders cannot exceed the cap. Read the clock after taking the lock.
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtext('erweb.founder.daily_cap'))",
        &[],
    )
    .await?;
    let now = Utc::now();
    let day_start = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .expect("midnight")
        .and_utc();
    let day_end = day_start + Days::new(1);
    let registrations_today = orgs_registry::read::founded_count(&tx, day_start, day_end)
        .await?
        .first()
        .and_then(|row| row.n)
        .unwrap_or_default();
    let cap = state.signup_daily_cap.ok_or_else(unavailable)?;
    if registrations_today >= cap {
        audit::create::web_event(
            &tx,
            &id(),
            "anonymous",
            None,
            "anonymous",
            false,
            "org.self_serve_capacity",
            &json!({"cap":cap}),
            trace_id(traceparent.as_deref()),
            None,
        )
        .await?;
        tx.commit().await?;
        return Err(Refusal(
            StatusCode::TOO_MANY_REQUESTS,
            "conflict",
            "we're at capacity for new workspaces today — try tomorrow".into(),
        )
        .into());
    }

    let org = input
        .slug
        .unwrap_or_else(|| slug::from_name(&input.display_name));
    if !slug::usable(&org) {
        return Err(slug_refusal(&tx, &org, false).await?);
    }
    if slug_taken(&tx, &org).await? {
        return Err(slug_refusal(&tx, &org, true).await?);
    }
    let user = id();
    let name = identity.name.as_deref().unwrap_or(&identity.email);
    if users::create::founder(&tx, &user, &identity.email, name).await? == 0
        || identities::create::link(
            &tx,
            &id(),
            &user,
            &identity.provider,
            &identity.sub,
            &identity.email,
            identity.hd.as_deref(),
            true,
        )
        .await?
            == 0
    {
        return Err(account_conflict().into());
    }
    let kind = provision::entity_type_name(entity_type);
    if orgs_registry::create::founder(
        &tx,
        &org,
        &input.display_name,
        &user,
        &identity.sub,
        kind,
        now,
    )
    .await?
        == 0
    {
        return Err(slug_refusal(&tx, &org, true).await?);
    }

    let setup = WorkspaceSetup {
        app: state,
        tx: &tx,
        org: &org,
        actor: format!("user:{}", identity.email),
        traceparent,
    };
    let plan = setup.profile()?.plan_as(&org, entity_type);
    let starter = setup.starter(entity_type)?;
    setup.set_actor().await?;
    let Some(org_id) = setup.reserve(&plan).await? else {
        return Err(slug_refusal(&tx, &org, true).await?);
    };
    setup.stage(&org_id, &starter).await?;
    setup
        .finish(&org_id, &user, &identity.email, entity_type, false)
        .await?;
    let (session, token) = issue_session(&tx, &user).await?;
    audit::create::web_event(
        &tx,
        &id(),
        &user,
        Some(&org),
        "user",
        false,
        "org.self_serve_provision",
        &json!({"slug":org,"entity_type":kind,"state":"provisioning"}),
        trace_id(setup.traceparent.as_deref()),
        Some(&session),
    )
    .await?;
    tx.commit().await?;
    Ok((org, token))
}

#[derive(Deserialize)]
struct StatusRequest {
    org: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Registered,
    Provisioning,
    ConfigReady,
    DatasetReady,
    KeysReady,
    Active,
}

#[derive(Serialize)]
pub(super) struct SignupStatus {
    org: String,
    phase: Phase,
    failed: bool,
}

struct FounderProgress {
    actor: sessions::read::IdentityRow,
    registration: orgs_registry::read::FounderStatusRow,
    status: SignupStatus,
    resume_on_entry: bool,
}

fn unknown_workspace() -> Refusal {
    Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "no such workspace".into(),
    )
}

async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<StatusRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let status = workspace_status(&state, &web_session::token_hash(&headers)?, input.org).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(status)))
}

pub(super) async fn workspace_status(
    state: &AppState,
    digest: &str,
    org: Option<String>,
) -> Result<SignupStatus, Refusal> {
    Ok(founder_progress(state, digest, org).await?.status)
}

async fn resume(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<StatusRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let data = workspace_resume(&state, &web_session::token_hash(&headers)?, input.org).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(data)))
}

pub(super) async fn workspace_resume(
    state: &AppState,
    digest: &str,
    org: Option<String>,
) -> Result<Value, Refusal> {
    let progress = founder_progress(state, digest, org).await?;
    let actor = progress.actor;
    let entity_type = progress
        .registration
        .founded_entity_type
        .as_deref()
        .and_then(provision::parse_entity_type)
        .unwrap_or(EntityType::Person);
    Ok(json!({
        "status": progress.status,
        "email": actor.email,
        "person_name": actor.display_name,
        "workspace_name": progress.registration.display_name,
        "entity_type": provision::entity_type_name(entity_type),
        "resume_on_entry": progress.resume_on_entry,
    }))
}

/// The workspace document already resolved the signed actor and their tenancy.
pub(super) async fn resume_on_workspace_entry(
    state: &AppState,
    user_id: &str,
    org: &str,
) -> Result<bool, Refusal> {
    let db = web_session::store(state).await?;
    let Some(registration) = orgs_registry::read::founder_status(&*db, org, user_id)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(false);
    };
    let workspace = pg::get_org(&db, org).await?;
    Ok(should_resume(&registration, workspace.as_ref()))
}

fn should_resume(
    registration: &orgs_registry::read::FounderStatusRow,
    workspace: Option<&pg::OrgDetail>,
) -> bool {
    match workspace {
        Some(workspace) if workspace.state == "provisioning" => true,
        Some(workspace) if workspace.state != "active" => false,
        _ => registration.provision_state.as_deref() == Some("failed"),
    }
}

async fn founder_progress(
    state: &AppState,
    digest: &str,
    org: Option<String>,
) -> Result<FounderProgress, Refusal> {
    let mut db = web_session::store(state).await?;
    let tx = db.transaction().await?;
    let actor = web_session::resolve(&tx, digest)
        .await?
        .ok_or_else(web_session::signed_out)?;
    let org = org_param(org)?;
    let registration = orgs_registry::read::founder_status(&tx, &org, &actor.user_id)
        .await?
        .into_iter()
        .next()
        .ok_or_else(unknown_workspace)?;
    tx.commit().await?;
    let registered = registration.provision_state.as_deref();
    let workspace = pg::get_org(&db, &org).await?;
    let (phase, failed) = current_phase(&db, &org, workspace.as_ref(), registered).await?;
    let resume_on_entry = should_resume(&registration, workspace.as_ref());
    Ok(FounderProgress {
        actor,
        registration,
        status: SignupStatus { org, phase, failed },
        resume_on_entry,
    })
}

async fn current_phase(
    db: &tokio_postgres::Client,
    org: &str,
    workspace: Option<&pg::OrgDetail>,
    registered: Option<&str>,
) -> Result<(Phase, bool), Refusal> {
    let failed = registered == Some("failed");
    let Some(workspace) = workspace else {
        return Ok((Phase::Registered, failed));
    };
    if workspace.state == "failed" {
        return Ok((Phase::Provisioning, true));
    }
    let failed = failed
        || (workspace.state == "provisioning" && provision_job_failed(db, &workspace.id).await?);
    if workspace.active_config_version.is_none() {
        return Ok((Phase::Provisioning, failed));
    }
    if pg::get_dataset(db, &workspace.id, "default")
        .await?
        .is_none()
    {
        return Ok((Phase::ConfigReady, failed));
    }
    let count = org_credentials::read::count_for_org(db, org)
        .await?
        .first()
        .and_then(|row| row.n)
        .unwrap_or_default();
    if count < 3 {
        return Ok((Phase::DatasetReady, failed));
    }
    if workspace.state == "active" && registered == Some("ready") {
        return Ok((Phase::Active, false));
    }
    Ok((Phase::KeysReady, failed))
}

fn org_param(org: Option<String>) -> Result<String, Refusal> {
    let org = org
        .filter(|org| !org.is_empty())
        .ok_or_else(|| validation("org is required"))?;
    if !crate::valid_org_name(&org) {
        return Err(unknown_workspace());
    }
    Ok(org)
}

async fn provision_job_failed(
    db: &impl GenericClient,
    org_id: &str,
) -> Result<bool, tokio_postgres::Error> {
    Ok(crate::latest_provision_job(db, org_id)
        .await?
        .is_some_and(|job| matches!(job.state.as_str(), "failed" | "canceled")))
}

async fn retry(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<StatusRequest>, JsonRejection>,
) -> Result<impl IntoResponse, Refusal> {
    let digest = web_session::token_hash(&headers)?;
    let org = body.ok().and_then(|Json(input)| input.org);
    let result = retry_workspace(&state, &headers, &digest, org).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

pub(super) async fn retry_workspace(
    state: &AppState,
    headers: &HeaderMap,
    digest: &str,
    org: Option<String>,
) -> Result<Value, Refusal> {
    let mut db = web_session::store(state).await?;
    let tx = db.transaction().await?;
    let actor = web_session::resolve(&tx, digest)
        .await?
        .ok_or_else(web_session::signed_out)?;
    let org = org_param(org)?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtext('erweb.founder.retry'), hashtext($1))",
        &[&org],
    )
    .await?;
    let registration = orgs_registry::read::founder_status(&tx, &org, &actor.user_id)
        .await?
        .into_iter()
        .next()
        .ok_or_else(unknown_workspace)?;
    let current = er_entities::org::read::by_name(&tx, &org)
        .await?
        .into_iter()
        .next();
    let should_retry = match current.as_ref() {
        Some(workspace) if workspace.state == "provisioning" => {
            registration.provision_state.as_deref() == Some("failed")
                || provision_job_failed(&tx, &workspace.id).await?
        }
        Some(workspace) if workspace.state != "active" => false,
        _ => registration.provision_state.as_deref() == Some("failed"),
    };
    if !should_retry {
        return Err(conflict("that workspace is not waiting for a retry"));
    }
    let entity_type = registration
        .founded_entity_type
        .as_deref()
        .and_then(provision::parse_entity_type)
        .unwrap_or(EntityType::Person);
    let setup = WorkspaceSetup {
        app: state,
        tx: &tx,
        org: &org,
        actor: format!("user:{}", actor.email),
        traceparent: crate::forwarded_traceparent_header(headers),
    };
    setup.set_actor().await?;
    let (org_id, already_active) = if let Some(workspace) = current {
        (workspace.id, workspace.state == "active")
    } else {
        let plan = setup.profile()?.plan_as(&org, entity_type);
        let org_id = setup
            .reserve(&plan)
            .await?
            .ok_or_else(|| conflict("that workspace address is now in use"))?;
        (org_id, false)
    };
    // Registrations from older versions can have failed before publishing the
    // starter. Keep the published version for any workspace that reached it.
    let default = er_entities::dataset::read::by_org_and_name(&tx, &org_id, "default").await?;
    if default
        .first()
        .is_none_or(|dataset| dataset.active_config_version.is_none())
    {
        let starter = setup.starter(entity_type)?;
        setup.stage(&org_id, &starter).await?;
    }
    setup
        .finish(
            &org_id,
            &actor.user_id,
            &actor.email,
            entity_type,
            already_active,
        )
        .await?;
    audit::create::web_event(
        &tx,
        &id(),
        &actor.user_id,
        Some(&org),
        if actor.super_admin {
            "super_admin"
        } else {
            "user"
        },
        false,
        "org.self_serve_retry",
        &json!({"state":"provisioning"}),
        trace_id(setup.traceparent.as_deref()),
        Some(&actor.session_id),
    )
    .await?;
    tx.commit().await?;
    Ok(json!({"org":org,"state":"provisioning"}))
}
