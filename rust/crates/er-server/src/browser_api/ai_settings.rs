//! Workspace settings with the existing browser response and a transaction for both stores.

use axum::extract::{Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::{Json, Router, routing::get};
use chrono::{DateTime, SecondsFormat, Utc};
use er_entities::erweb::{audit, org_ai_settings, org_members};
use er_ids::{IdFactory, UlidFactory};
use serde::Serialize;
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, IsolationLevel, Transaction, error::SqlState};

use super::{Workspace, not_found, require_same_origin, session_hash};
use crate::web_session::{self, BrowserIdentity, Refusal, signed_out};
use crate::{AppState, Principal, Role, ai_review, pg};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/orgs/{org}/ai-settings", get(read).put(write))
}

#[derive(PartialEq)]
struct Snapshot {
    control: pg::AiSettings,
    previous: Option<org_ai_settings::read::ForBrowserRow>,
}

impl Snapshot {
    async fn load(client: &impl GenericClient, org: &str, org_id: &str) -> Result<Self, Refusal> {
        let (control, previous) = tokio::try_join!(
            pg::ai_settings(client, org_id),
            org_ai_settings::read::for_browser(client, org),
        )
        .map_err(settings_db_error)?;
        Ok(Self {
            control,
            previous: previous.into_iter().next(),
        })
    }

    async fn lift_previous_choice(
        &mut self,
        client: &impl GenericClient,
        org_id: &str,
    ) -> Result<(), Refusal> {
        if let Some(row) = self.previous.as_ref()
            && !self.control.configured
        {
            er_entities::org_ai_setting::create::inherit_web_choice(
                client,
                &er_ids::new_v7(),
                org_id,
                row.enabled,
                row.model.as_deref(),
                row.ciphertext.is_some(),
                &row.updated_by,
                row.updated_at,
            )
            .await
            .map_err(settings_db_error)?;
            self.control = pg::ai_settings(client, org_id)
                .await
                .map_err(settings_db_error)?;
        }
        Ok(())
    }

    fn model(&self) -> Option<&str> {
        if self.control.configured {
            self.control.model.as_deref()
        } else {
            self.previous.as_ref().and_then(|row| row.model.as_deref())
        }
    }

    fn enabled(&self, deployment_has_key: bool) -> bool {
        if self.control.configured {
            self.control.enabled
        } else {
            self.previous
                .as_ref()
                .map_or(deployment_has_key, |row| row.enabled)
        }
    }

    fn view(&self, deployment_has_key: bool) -> SettingsView {
        let old = self.previous.as_ref();
        SettingsView {
            enabled: self.enabled(deployment_has_key),
            model: self.model().map(str::to_owned),
            key_set: old.is_some_and(|row| row.ciphertext.is_some()),
            key_set_at: old
                .and_then(|row| row.key_set_at)
                .map(|at| at.to_rfc3339_opts(SecondsFormat::Millis, true)),
            configured: self.control.configured || old.is_some(),
            updated_by: self
                .control
                .updated_by
                .clone()
                .or_else(|| old.map(|row| row.updated_by.clone())),
            updated_at: self.control.updated_at.map_or_else(
                || old.map(|row| row.updated_at.to_rfc3339_opts(SecondsFormat::Millis, true)),
                |at| Some(at.to_rfc3339()),
            ),
            deployment_has_key,
        }
    }
}

#[derive(Serialize)]
struct SettingsView {
    enabled: bool,
    model: Option<String>,
    key_set: bool,
    key_set_at: Option<String>,
    configured: bool,
    updated_by: Option<String>,
    updated_at: Option<String>,
    deployment_has_key: bool,
}

fn conflict() -> Refusal {
    Refusal(
        StatusCode::CONFLICT,
        "conflict",
        "AI settings changed while this request was in progress. Reload and try again.".into(),
    )
}

fn settings_db_error(error: tokio_postgres::Error) -> Refusal {
    if error.code() == Some(&SqlState::T_R_SERIALIZATION_FAILURE) {
        conflict()
    } else {
        error.into()
    }
}

struct WorkspaceAccess {
    identity: BrowserIdentity,
    principal: Principal,
    org_id: String,
}

async fn scope(
    tx: &Transaction<'_>,
    session: &str,
    org: &str,
    headers: &HeaderMap,
    minimum: Role,
) -> Result<WorkspaceAccess, Refusal> {
    let actor = web_session::resolve(tx, session)
        .await
        .map_err(settings_db_error)?
        .ok_or_else(signed_out)?;
    let grants = org_members::read::for_user(tx, &actor.user_id)
        .await
        .map_err(settings_db_error)?;
    let identity = BrowserIdentity { actor, grants };
    let principal = identity.tenant_principal(org, headers)?;
    if principal.role < minimum {
        return Err(Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            format!("requires the {} role in {org}", minimum.as_str()),
        ));
    }
    let org_id = er_entities::org::read::by_name(tx, org)
        .await
        .map_err(settings_db_error)?
        .into_iter()
        .next()
        .filter(|row| row.state != "purging")
        .ok_or_else(not_found)?
        .id;
    Ok(WorkspaceAccess {
        identity,
        principal,
        org_id,
    })
}

async fn read(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Result<Json<SettingsView>, Refusal> {
    let session = session_hash(&headers)?;
    let mut client = web_session::store(&state).await?;
    let tx = client.transaction().await?;
    let access = scope(&tx, &session, &org, &headers, Role::Viewer).await?;
    let mut snapshot = Snapshot::load(&tx, &org, &access.org_id).await?;
    snapshot.lift_previous_choice(&tx, &access.org_id).await?;
    tx.commit().await?;
    Ok(Json(snapshot.view(state.browser_ai.deployment_available())))
}

pub(super) struct AssistantAccess {
    pub principal: Principal,
    pub actor: er_entities::erweb::sessions::read::IdentityRow,
    pub org_id: String,
    pub dataset_id: String,
    pub provider: ai_review::Deployment,
    pub model: String,
}

pub(super) async fn assistant_access(
    state: &AppState,
    org: &str,
    dataset: &str,
    headers: &HeaderMap,
    minimum: Role,
    unavailable: &str,
) -> Result<AssistantAccess, Refusal> {
    let session = session_hash(headers)?;
    let mut client = web_session::store(state).await?;
    let tx = client.transaction().await?;
    let access = scope(&tx, &session, org, headers, minimum).await?;
    if !crate::valid_org_name(dataset) {
        return Err(not_found());
    }
    let dataset_id = er_entities::dataset::read::by_org_and_name(&tx, &access.org_id, dataset)
        .await?
        .into_iter()
        .next()
        .filter(|row| row.state != "purging")
        .ok_or_else(not_found)?
        .id;
    let mut settings = Snapshot::load(&tx, org, &access.org_id).await?;
    settings.lift_previous_choice(&tx, &access.org_id).await?;
    tx.commit().await?;
    let key = Credential::previous(settings.previous.as_ref());
    let (provider, model) = state
        .browser_ai
        .select(
            settings.enabled(state.browser_ai.deployment_available()),
            settings.model(),
            key.ciphertext.is_some(),
            key.open(state, org),
        )
        .map_err(|why| {
            Refusal(
                StatusCode::SERVICE_UNAVAILABLE,
                "internal",
                format!("{unavailable}: {why}"),
            )
        })?;
    Ok(AssistantAccess {
        principal: access.principal,
        actor: access.identity.actor,
        org_id: access.org_id,
        dataset_id,
        provider,
        model,
    })
}

enum Change {
    Preserve,
    Clear,
    Set(String),
}

struct Input {
    enabled: bool,
    model: Change,
    api_key: Change,
}

fn validation(message: impl Into<String>) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        message.into(),
    )
}

fn field(value: &Value, name: &str, minimum: usize, maximum: usize) -> Result<Change, Refusal> {
    match value.get(name) {
        None => Ok(Change::Preserve),
        Some(Value::Null) => Ok(Change::Clear),
        Some(Value::String(value))
            if (minimum..=maximum).contains(&value.trim().encode_utf16().count()) =>
        {
            Ok(Change::Set(value.trim().into()))
        }
        _ => Err(validation(format!(
            "{name} must be {minimum} to {maximum} characters, or null"
        ))),
    }
}

impl Input {
    fn parse(body: Result<Json<Value>, JsonRejection>) -> Result<Self, Refusal> {
        let Json(value) = body.map_err(|_| validation("enabled is required"))?;
        let enabled = value
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| validation("enabled must be a boolean"))?;
        Ok(Self {
            enabled,
            model: field(&value, "model", 1, crate::AI_MODEL_MAX_LEN)?,
            api_key: field(&value, "api_key", 8, 500)?,
        })
    }
}

#[derive(Default)]
struct Credential {
    ciphertext: Option<String>,
    nonce: Option<String>,
    set_at: Option<DateTime<Utc>>,
}

impl Credential {
    fn previous(row: Option<&org_ai_settings::read::ForBrowserRow>) -> Self {
        row.map_or_else(Self::default, |row| Self {
            ciphertext: row.ciphertext.clone(),
            nonce: row.nonce.clone(),
            set_at: row.key_set_at,
        })
    }

    fn open(&self, state: &AppState, org: &str) -> Option<String> {
        state.web_vault.as_ref()?.model_key(
            org,
            self.ciphertext.as_deref()?,
            self.nonce.as_deref()?,
        )
    }

    fn seal(state: &AppState, org: &str, key: String) -> Result<Self, Refusal> {
        let (ciphertext, nonce) = state
            .web_vault
            .as_ref()
            .and_then(|vault| vault.seal_model_key(org, key))
            .ok_or_else(|| {
                Refusal(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "internal",
                    "the model credential store is unavailable".into(),
                )
            })?;
        Ok(Self {
            ciphertext: Some(ciphertext),
            nonce: Some(nonce),
            set_at: Some(Utc::now()),
        })
    }
}

struct Candidate {
    enabled: bool,
    model: Option<String>,
    key: Credential,
}

impl Candidate {
    async fn verify(
        state: &AppState,
        org: &str,
        snapshot: &Snapshot,
        input: Input,
    ) -> Result<Self, Refusal> {
        let model = match input.model {
            Change::Preserve => snapshot.model().map(str::to_owned),
            Change::Clear => None,
            Change::Set(model) => Some(model),
        };
        let key = match input.api_key {
            Change::Preserve => Credential::previous(snapshot.previous.as_ref()),
            Change::Clear => Credential::default(),
            Change::Set(key) => Credential::seal(state, org, key)?,
        };
        let candidate = Self {
            enabled: input.enabled,
            model,
            key,
        };
        if candidate.enabled {
            let (deployment, model) = state
                .browser_ai
                .select(
                    true,
                    candidate.model.as_deref(),
                    candidate.key.ciphertext.is_some(),
                    candidate.key.open(state, org),
                )
                .map_err(|reason| validation(format!("cannot enable AI: {reason}")))?;
            let refused =
                |error| validation(format!("this AI configuration does not work: {error}"));
            let client = ai_review::client(&deployment, &model).map_err(refused)?;
            client.verify_access().await.map_err(refused)?;
        }
        Ok(candidate)
    }

    async fn save(
        &self,
        tx: &Transaction<'_>,
        org: &str,
        access: &WorkspaceAccess,
    ) -> Result<pg::AiSettings, Refusal> {
        let identity = &access.identity.actor;
        tx.execute(
            "SELECT set_config('er.actor', $1, true)",
            &[&access.principal.actor],
        )
        .await
        .map_err(settings_db_error)?;
        org_ai_settings::create::write_browser(
            tx,
            org,
            self.enabled,
            self.model.as_deref(),
            self.key.ciphertext.as_deref(),
            self.key.nonce.as_deref(),
            self.key.set_at,
            &identity.email,
        )
        .await
        .map_err(settings_db_error)?;
        let updated = pg::put_ai_settings(
            tx,
            &access.org_id,
            self.enabled,
            self.model.as_deref(),
            self.key.ciphertext.is_some(),
            &access.principal.actor,
        )
        .await
        .map_err(settings_db_error)?;
        audit::create::web_event(
            tx,
            &UlidFactory.new_id().to_ascii_lowercase(),
            &identity.user_id,
            Some(org),
            access.principal.role.as_str(),
            identity.super_admin && identity.acting_org.is_some(),
            "org.ai_settings",
            &json!({"enabled": updated.enabled, "model": updated.model, "key_set": updated.own_key}),
            access.principal.trace_context.as_deref().and_then(|trace| trace.split('-').nth(1)),
            Some(&identity.session_id),
        )
        .await
        .map_err(settings_db_error)?;
        Ok(updated)
    }
}

async fn write(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<SettingsView>, Refusal> {
    require_same_origin(&web, &headers)?;
    let session = session_hash(&headers)?;
    let (org_id, expected) = {
        let mut client = web_session::store(&state).await?;
        let tx = client.transaction().await?;
        let access = scope(&tx, &session, &org, &headers, Role::Admin).await?;
        let snapshot = Snapshot::load(&tx, &org, &access.org_id).await?;
        tx.commit().await?;
        (access.org_id, snapshot)
    };
    let candidate = Candidate::verify(&state, &org, &expected, Input::parse(body)?).await?;

    // The provider call holds no database transaction. Recheck the actor and both
    // rows before publishing, and let PostgreSQL reject a concurrent update.
    let mut client = web_session::store(&state).await?;
    let tx = client
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;
    let access = scope(&tx, &session, &org, &headers, Role::Admin).await?;
    if access.org_id != org_id || Snapshot::load(&tx, &org, &org_id).await? != expected {
        return Err(conflict());
    }
    let updated = candidate.save(&tx, &org, &access).await?;
    let saved = Snapshot::load(&tx, &org, &org_id).await?;
    tx.commit().await.map_err(settings_db_error)?;
    crate::record_ai_setting_change(&client, &org, &org_id, &access.principal.actor, &updated)
        .await;
    Ok(Json(saved.view(state.browser_ai.deployment_available())))
}
