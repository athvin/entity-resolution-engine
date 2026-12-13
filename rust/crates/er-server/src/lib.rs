//! `er-server` — the Rust control plane (P3), an axum port of the Python
//! `erserver` FastAPI app (`server/src/erserver/api.py`). It replaces FastAPI as
//! the orgs / jobs / config / read-path HTTP surface.
//!
//! STATUS. The control plane runs over EITHER an in-memory store or the real
//! Postgres SKIP-LOCKED queue in [`pg`] — chosen per [`AppState`] by whether a
//! DSN is set (`ER_PG_DSN`); handlers connect to Postgres per-request (no pool),
//! mirroring the Python `db.connect(dsn)` model. Live surfaces:
//!   - orgs CRUD + lifecycle (create/list/get/suspend/resume),
//!   - jobs (enqueue/list/get/cancel) over the SKIP-LOCKED queue, dispatched
//!     through their compiled DAGs,
//!   - config versions (create/list/get/active/publish, with tier classification),
//!   - the DuckLake-backed read API in [`read`] (golden-records list/detail,
//!     metrics, duplicates, match-scores, records, reviews, assertions, imports,
//!     runs) — resolves each org to its lake from `orgs.env` and reads
//!     `lake.main.*` snapshot-pinned.
//!
//! AUTH ([`Principal`] / [`Role`] / `guard`): every `/v1` route is behind a
//! bearer boundary resolving either the static operator token or an
//! `erk_{key_id}_{secret}` API key (SHA-256-hashed at rest, never argon2). The
//! role lattice viewer<steward<admin<operator and the 404-on-cross-org-scope /
//! 403-on-insufficient-role rules are ported from `auth.py`. Error bodies are
//! the FastAPI `{detail}` shape the frontend BFF parses.
//!
//! NOT YET PORTED: the steward WRITE surface (assertion create/delete, review
//! resolve, unmerge, job resume) and merge-plans — they need the review /
//! assertion / run-tracking data-plane stages that were removed with the Python.
//! OIDC BFF auth and the k8s launcher are infrastructure-bound. The mailer is
//! live ([`mail`], `POST /v1/email`) but inert until an environment configures a
//! backend. Unit tests are network-free (`tests/http.rs`); the Postgres +
//! DuckLake paths are gated (`ER_TEST_PG_DSN`, `DEDUPE_E2E_DUCKLAKE`).

pub mod ai_review;
pub mod api_check;
pub mod bedrock;
pub mod bindings;
pub mod browser_api;
pub mod browser_assets;
pub mod config_assist;
pub mod config_check;
pub mod connections;
/// Durable delivery for messages received through the website.
pub mod contact;
pub mod cost_aws;
pub mod cost_roll;
pub mod cron;
pub mod customer_api;
pub mod dags;
pub mod delivery;
mod dictionary_edit;
pub mod dispatcher;
pub mod dispatcher_bin;
pub mod duckfleet_artifacts;
mod duckfleet_reads;
mod duckfleet_tasks;
pub mod errfmt;
pub mod exec_task;
pub mod executor;
pub mod exports;
pub mod extract_params;
pub(crate) mod fixups;
mod lake_reads;
pub mod lead_convert;
pub mod mail;
mod manual_merge_selection;
pub mod merge_apply;
pub mod merge_restore;
pub mod migrate_plan;
pub mod openapi;
pub mod ops;
pub mod pg;
pub mod preview_job;
pub mod pricing;
pub mod profile_narrative;
pub mod profile_params;
pub mod provision;
mod publication;
pub mod purge;
pub mod read;
pub mod remote_attempts;
pub mod result_delivery;
pub mod runctx;
pub mod s3_ingest;
pub mod salesforce;
pub mod satoken;
pub mod schema;
pub mod sf_apply;
pub mod sf_oauth;
pub mod shutdown;
mod source_activation;
pub mod source_analysis;
mod source_draft;
pub mod survivorship_suggest;
pub mod taskpg;
pub mod telemetry;
pub mod uploads;
pub mod upsert_apply;
pub mod urlguard;
mod web_ai;
mod web_identities;
mod web_impersonation;
mod web_invitations;
mod web_members;
mod web_merge;
pub mod web_migrate;
mod web_mutation_audit;
mod web_password;
mod web_session;
mod web_signup;
mod web_sso;
mod web_unmerge;
mod web_vault;
pub mod webhook;
pub mod writeback;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use er_config::{Config, config_hash, load_config_str};

use axum::Extension;
use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{FromRequestParts, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt as _;

/// A queued unit of pipeline work (S-queue). `state` walks
/// queued -> running -> {succeeded, failed, canceled}. Re-exported from the
/// generated entity crate so the queue, handlers and dispatcher share one
/// definition (the full `jobs` row, not a hand-picked projection).
pub use er_entities::job::Job;

/// The job queue behind the API. In-memory here; the production impl is the
/// Postgres SKIP-LOCKED queue (`erserver/queue.py`), a drop-in backend swap.
#[derive(Default)]
struct JobStore {
    next: u64,
    jobs: Vec<Job>,
}

/// Process-wide server state. The OIDC verifier will join here when its
/// infrastructure lands.
///
/// The job-queue backend is chosen by `dsn`: `None` uses the in-memory
/// `JobStore` (the HTTP unit tests + the local dev default); `Some(dsn)` routes
/// the job handlers to the Postgres SKIP-LOCKED queue in [`pg`], connecting
/// per request. Browser session lookup and logout use a separate bounded pool.
#[derive(Clone)]
pub struct AppState {
    duckfleet_reads: Option<Result<duckfleet_reads::Config, String>>,
    /// The operator bearer token (cross-org admin). Empty disables operator auth.
    pub operator_token: String,
    store: Arc<Mutex<JobStore>>,
    dsn: Option<String>,
    web_sessions: Option<web_session::SessionStore>,
    web_public_base_url: String,
    google_sso: Option<Arc<web_sso::Google>>,
    pending_signin: Option<Arc<web_sso::PendingSignIn>>,
    signup_daily_cap: Option<i64>,
    /// Outbound email. Defaults to [`mail::Mailer::off`], which is why the
    /// network-free unit tests can construct a state without configuring one:
    /// `POST /v1/email` then answers 503, exactly as an environment with no mail
    /// backend does.
    mail: Arc<mail::Mailer>,
    contact_queue_url: Option<String>,
    /// The `POST /v1/orgs/{org}/datasets/{ds}/imports` body cap, enforced both as the route's
    /// body limit and while the part streams. Defaults to
    /// [`DEFAULT_MAX_IMPORT_BYTES`]; configurable so an operator can tighten it
    /// and so the oversize path is testable without a 256 MiB request.
    max_import_bytes: usize,
    /// Enable accepted configuration writes after work-order readers are deployed.
    write_accepted_config_pins: bool,
    /// Redirect URIs a delegated Salesforce authorization may return to
    /// (#994), from `ER_SF_OAUTH_REDIRECT_URIS` (comma-separated). Empty means
    /// delegated authorization is not configured: starting one is a 503.
    sf_redirect_uris: Vec<String>,
    /// How long a purge waits before dropping data (#544):
    /// `ER_PURGE_GRACE_HOURS`, default seven days.
    purge_grace_seconds: i64,
    /// The tenant auto-provisioning target (D8), or `None` when provisioning is
    /// off — in which case `POST /v1/orgs` without a `config_path` keeps
    /// answering 503, exactly as it did before provisioning existed.
    ///
    /// Held on the state rather than read from the environment inside the
    /// handler, for the same reason `mail` is: a test needs to construct one
    /// directly. Setting process env from a test is not an option here —
    /// `std::env::set_var` is `unsafe` in edition 2024 and the workspace denies
    /// `unsafe_code`.
    provision: Option<provision::Profile>,
    /// Set when provisioning IS configured but configured wrongly. Kept apart
    /// from `None` on purpose: an operator who opted in and made a typo should
    /// see which variable is wrong, not a 503 that says provisioning is off.
    provision_error: Option<String>,
    /// The projected-ServiceAccount-token verifier (§6.4), present only when
    /// this process runs as a pod. `None` leaves the attempt channel
    /// fallback-token-only, exactly as before.
    sa_verifier: Option<Arc<satoken::Verifier>>,
    /// The deployment's model provider (#1613, #1812): the first-party API
    /// on `ER_ANTHROPIC_API_KEY`, whose key is handed to an `ai_review` pod in
    /// its work order and to nothing else, or Amazon Bedrock on this
    /// process's AWS identity, which hands the pod only where and what to
    /// invoke. `None` when the deployment has none — the job's `prepare` then
    /// fails naming what to set. On the state rather than read in the handler
    /// for the reason `provision` is: a test has to set it.
    anthropic: Option<ai_review::Deployment>,
    browser_ai: web_ai::ProviderConfig,
    web_vault: Option<Arc<web_vault::WebVault>>,
    /// Set when `ER_AI_PROVIDER` is configured wrongly (an unknown provider,
    /// Bedrock without a region), so a 503 names what is missing instead of
    /// a key a Bedrock deployment does not need. Kept apart from `None` for
    /// `provision_error`'s reason.
    ai_misconfigured: Option<String>,
    /// The AWS principal an S3 connection's role must trust (#1662), from
    /// `ER_CONNECTION_PRINCIPAL_ARN_LIKE`. `Ok(None)` when the deployment
    /// configures none and `Err` when it configures one wrongly: both answer
    /// 503 with what is missing, never a guessed account. On the state for the
    /// reason `provision` is: a test has to set it.
    aws_principal: Result<Option<connections::AwsPrincipal>, String>,
}

impl AppState {
    /// A state with the given operator bearer and an empty in-memory job queue.
    #[must_use]
    pub fn new(operator_token: String) -> Self {
        AppState {
            operator_token,
            store: Arc::new(Mutex::new(JobStore::default())),
            dsn: None,
            web_sessions: None,
            web_public_base_url: String::new(),
            google_sso: None,
            pending_signin: None,
            signup_daily_cap: Some(25),
            mail: Arc::new(mail::Mailer::off()),
            contact_queue_url: None,
            max_import_bytes: DEFAULT_MAX_IMPORT_BYTES,
            write_accepted_config_pins: false,
            sf_redirect_uris: Vec::new(),
            purge_grace_seconds: crate::purge::grace_seconds(),
            provision: None,
            provision_error: None,
            sa_verifier: None,
            duckfleet_reads: None,
            anthropic: None,
            browser_ai: web_ai::ProviderConfig::default(),
            web_vault: None,
            ai_misconfigured: None,
            aws_principal: Ok(None),
        }
    }

    /// A state whose job handlers run against the Postgres control DB at `dsn`
    /// (connect-per-request). The caller is responsible for having applied the
    /// schema ([`pg::ensure_schema`]) at boot.
    #[must_use]
    pub fn with_pg(operator_token: String, dsn: String) -> Self {
        AppState {
            operator_token,
            store: Arc::new(Mutex::new(JobStore::default())),
            web_sessions: Some(web_session::SessionStore::new(dsn.clone())),
            web_public_base_url: String::new(),
            google_sso: None,
            pending_signin: None,
            signup_daily_cap: Some(25),
            dsn: Some(dsn),
            mail: Arc::new(mail::Mailer::off()),
            contact_queue_url: None,
            max_import_bytes: DEFAULT_MAX_IMPORT_BYTES,
            write_accepted_config_pins: false,
            sf_redirect_uris: Vec::new(),
            purge_grace_seconds: crate::purge::grace_seconds(),
            provision: None,
            provision_error: None,
            sa_verifier: None,
            duckfleet_reads: None,
            anthropic: None,
            browser_ai: web_ai::ProviderConfig::default(),
            web_vault: None,
            ai_misconfigured: None,
            aws_principal: Ok(None),
        }
    }

    /// Use the configured website origin for links sent to a browser user.
    #[must_use]
    pub fn with_web_public_base_url(mut self, mut origin: String) -> Self {
        origin.truncate(origin.trim_end_matches('/').len());
        self.web_public_base_url = origin;
        self
    }

    /// Configure the provider and self-serve admission from the web environment.
    #[must_use]
    pub fn with_web_signin(mut self, get: impl Fn(&str) -> Option<String>) -> Self {
        self.google_sso = web_sso::Google::from_lookup(&get).map(Arc::new);
        self.pending_signin = web_sso::PendingSignIn::from_lookup(&get).map(Arc::new);
        self.signup_daily_cap = get("ERWEB_SIGNUP_DAILY_CAP").map_or(Some(25), |raw| {
            raw.trim().parse().ok().filter(|cap| *cap > 0)
        });
        if self.pending_signin.as_ref().is_some_and(|s| s.can_found)
            && self.signup_daily_cap.is_none()
        {
            tracing::error!("ERWEB_SIGNUP_DAILY_CAP must be a positive integer");
        }
        self
    }

    /// Attach the projected-ServiceAccount-token verifier (§6.4). Absent, the
    /// attempt channel accepts only the per-attempt fallback token.
    #[must_use]
    pub fn with_sa_verifier(mut self, verifier: Option<satoken::Verifier>) -> Self {
        self.sa_verifier = verifier.map(Arc::new);
        self
    }

    /// Attach a mail backend. Separate from the constructors because building a
    /// SES client is async and these are not.
    #[must_use]
    pub fn with_mail(mut self, mailer: mail::Mailer) -> Self {
        self.mail = Arc::new(mailer);
        self
    }

    /// Set the tenant auto-provisioning target. `Ok(None)` leaves provisioning
    /// off; `Err` records the misconfiguration so the handler can name it.
    #[must_use]
    pub fn with_provision(
        mut self,
        profile: Result<Option<provision::Profile>, provision::ProfileError>,
    ) -> Self {
        match profile {
            Ok(p) => self.provision = p,
            Err(e) => self.provision_error = Some(e.to_string()),
        }
        self
    }

    /// Override the import body cap: the `POST /v1/orgs/{org}/datasets/{ds}/imports` route's
    /// body limit and the running byte count while the part streams.
    #[must_use]
    pub fn with_max_import_bytes(mut self, bytes: usize) -> Self {
        self.max_import_bytes = bytes;
        self
    }

    /// Enable accepted configuration pin writes. Work-order readers are always active.
    #[must_use]
    pub fn with_accepted_config_pin_writes(mut self, enabled: bool) -> Self {
        self.write_accepted_config_pins = enabled;
        self
    }

    /// Allow these redirect URIs for delegated Salesforce authorization.
    #[must_use]
    pub fn with_salesforce_redirects(mut self, uris: Vec<String>) -> Self {
        self.sf_redirect_uris = uris;
        self
    }

    /// The deployment's model provider for AI work (#1613, #1812).
    #[must_use]
    pub fn with_anthropic(mut self, deployment: Option<ai_review::Deployment>) -> Self {
        self.anthropic = deployment;
        self.ai_misconfigured = None;
        self
    }

    /// Configure the vault shared with the browser credential writer.
    ///
    /// # Errors
    /// Returns a configuration error when the supplied key cannot open AES-256 envelopes.
    pub fn with_web_vault(mut self, encoded: &str) -> Result<Self, &'static str> {
        self.web_vault = Some(Arc::new(
            web_vault::WebVault::from_base64(encoded)
                .ok_or("ERWEB_CREDENTIAL_KEY must be a base64-encoded 32-byte key")?,
        ));
        Ok(self)
    }

    /// Load the model provider used by the browser from the web deployment's settings.
    #[must_use]
    pub fn with_web_ai(mut self, get: impl Fn(&str) -> Option<String>) -> Self {
        self.browser_ai = web_ai::ProviderConfig::from_lookup(&get);
        self
    }

    /// The deployment's model provider as [`ai_review::Deployment::from_env`]
    /// read it: `Err` records the misconfiguration so a 503 can name it.
    #[must_use]
    pub fn with_ai(mut self, deployment: Result<Option<ai_review::Deployment>, String>) -> Self {
        match deployment {
            Ok(d) => {
                self.anthropic = d;
                self.ai_misconfigured = None;
            }
            Err(why) => {
                self.anthropic = None;
                self.ai_misconfigured = Some(why);
            }
        }
        self
    }

    /// Why a proposal carries no model reading when no provider reaches the
    /// server: a misconfigured deployment says so; anything else is the
    /// missing key it always was (`no_key` on the wire either way).
    fn ai_skipped(&self, settings: &pg::AiSettings) -> source_analysis::Skipped {
        if !settings.own_key && self.ai_misconfigured.is_some() {
            source_analysis::Skipped::Unconfigured
        } else {
            source_analysis::Skipped::NoKey
        }
    }

    /// Why no deployment provider is available, in words a 503 can carry:
    /// the misconfiguration when there is one, else the missing key.
    fn ai_unavailable(&self) -> String {
        self.ai_misconfigured.as_ref().map_or_else(
            || ai_review::NO_KEY.to_string(),
            |why| format!("the deployment's AI provider is misconfigured: {why}"),
        )
    }

    /// The AWS principal an S3 connection's role must trust (#1662).
    #[must_use]
    pub fn with_aws_principal(
        mut self,
        principal: Result<Option<connections::AwsPrincipal>, String>,
    ) -> Self {
        self.aws_principal = principal;
        self
    }

    /// The purge grace period in seconds (#544); tests set zero.
    #[must_use]
    pub fn with_purge_grace_seconds(mut self, seconds: i64) -> Self {
        self.purge_grace_seconds = seconds.max(0);
        self
    }
}

/// Connect to the control DB for one request, mapping a failure to a 500. The
/// error response is boxed to keep the `Result` small (`clippy::result_large_err`).
async fn connect_pg(dsn: &str) -> Result<tokio_postgres::Client, Box<axum::response::Response>> {
    pg::connect(dsn).await.map_err(|e| {
        Box::new(
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "detail": format!("db connect: {e}") })),
            )
                .into_response(),
        )
    })
}

/// Map a Postgres query error to a 500 response.
/// Resolve the path org (its NAME — the routing handle) to its row, or the
/// standard scope-safe 404. Child tables carry `org_id` (the org's UUIDv7), so
/// every org-scoped handler resolves once and threads `row.id` to the queries.
async fn org_or_404(
    client: &tokio_postgres::Client,
    org: &str,
) -> Result<pg::OrgDetail, Box<axum::response::Response>> {
    match pg::get_org(client, org).await {
        // An org being purged (#544) is gone to every route that resolves it.
        Ok(Some(row)) if row.state != "purging" => Ok(row),
        Ok(_) => Err(Box::new(
            (
                StatusCode::NOT_FOUND,
                Json(json!({ "detail": format!("no org '{org}'") })),
            )
                .into_response(),
        )),
        Err(e) => Err(Box::new(pg_err(e))),
    }
}

fn pg_err(e: tokio_postgres::Error) -> axum::response::Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "detail": format!("db: {}", errfmt::chain(&e)) })),
    )
        .into_response()
}

/// An org/dataset env write refusal: a credential-shaped key is the caller's
/// mistake (422, and the message names the key — never a value); a database
/// failure is the usual 500.
fn env_write_err(e: pg::EnvWriteError) -> axum::response::Response {
    match e {
        pg::EnvWriteError::CredentialKey(_) => {
            detail_err(StatusCode::UNPROCESSABLE_ENTITY, e.to_string())
        }
        pg::EnvWriteError::Pg(e) => pg_err(e),
    }
}

/// A `{ "detail": … }` error body — the FastAPI shape the frontend BFF parses
/// (`proxy.ts` reads `detail`, and keys its user-facing mapping on the status).
fn detail_err(code: StatusCode, msg: impl Into<String>) -> axum::response::Response {
    (code, Json(json!({ "detail": msg.into() }))).into_response()
}

/// A landing gate's refusal: the response to send, plus the reason in words
/// when the gate itself raised it.
///
/// `delivery_preconditions` has two kinds of caller now. The HTTP handlers want
/// the response, byte for byte as before. E9c's poller wants the *reason*,
/// because a skipped auto-ingest has no reader but a log line, and "the gate
/// refused with 422" tells a tenant nothing about which of their files was
/// ignored or why.
///
/// `detail` is `Option` rather than always-present on purpose, and the
/// alternative is why: carrying a reason for every refusal would mean giving
/// `org_or_404` and `org_active_config` this type too, and those have 43 and 10
/// callers. A refusal passed through from one of them arrives already rendered
/// and keeps its exact body — the poller falls back to the status for those,
/// and they are the refusals it cannot reach anyway (the org was listed
/// moments earlier).
pub(crate) struct Refusal {
    response: axum::response::Response,
    detail: Option<String>,
}

impl Refusal {
    fn new(code: StatusCode, detail: impl Into<String>) -> Box<Self> {
        let detail = detail.into();
        Box::new(Self {
            response: detail_err(code, detail.clone()),
            detail: Some(detail),
        })
    }

    /// The reason in words, for a caller with nowhere to send a response.
    pub(crate) fn reason(&self) -> String {
        self.detail
            .clone()
            .unwrap_or_else(|| format!("refused with {}", self.response.status()))
    }
}

impl From<Box<axum::response::Response>> for Box<Refusal> {
    fn from(response: Box<axum::response::Response>) -> Self {
        Box::new(Refusal {
            response: *response,
            detail: None,
        })
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> axum::response::Response {
        self.response
    }
}

/// Refuse an operation on a tenant that is not `active`, as a 409 naming the
/// state it is in. `what` is the plural noun for the thing being refused
/// ("jobs", "assertions") so the message reads like the imports one.
///
/// Every handler that ENQUEUES work has to call this. The guarantee is stated in
/// the tenant-admin UI — "a suspended tenant refuses jobs, imports and steward
/// actions until resumed" — and it was only partly true. Four enqueue paths
/// already refused, each in its own idiom: `delivery_preconditions` compares
/// `org_row.state`, `publish_config_version` compares a separately-fetched
/// `org_state`, and `put_lexicon` uses a match guard
/// (`Ok(Some(o)) if o.state == "active"`). Three did not refuse at all —
/// `create_job`, `add_assertion` and `record_overlay_action` went role-check →
/// org-exists → `pg::enqueue` — so a suspended tenant could be made to spend
/// compute and mutate its own lake through any of those three doors.
///
/// A shared helper rather than a fourth hand-written spelling, because four
/// idioms for one rule is precisely how the next handler gets forgotten. The
/// existing three are left alone: each is load-bearing where it sits (publish
/// needs its check atomic with the version repoint), and rewriting them would
/// put behaviour changes in a bug-fix diff.
///
/// Boxed like `org_or_404`'s error, because an axum `Response` is large enough
/// that clippy's `result_large_err` refuses it unboxed.
/// [`refuse_unless_active`] down to the dataset: the org must be active AND
/// the dataset must be active, the 409 naming whichever is not. A suspended
/// dataset refuses work without touching its siblings — the point of
/// per-dataset lifecycle.
fn refuse_unless_active_dataset(
    org: &pg::OrgDetail,
    d: &pg::DatasetDetail,
    what: &str,
) -> Result<(), Box<axum::response::Response>> {
    refuse_unless_active(org, what)?;
    if d.state == "active" {
        return Ok(());
    }
    Err(Box::new(detail_err(
        StatusCode::CONFLICT,
        format!(
            "dataset '{}' is {}; {what} are accepted only when active",
            d.name, d.state
        ),
    )))
}

fn refuse_unless_active(
    org: &pg::OrgDetail,
    what: &str,
) -> Result<(), Box<axum::response::Response>> {
    if org.state == "active" {
        return Ok(());
    }
    Err(Box::new(detail_err(
        StatusCode::CONFLICT,
        format!(
            "org '{}' is {}; {what} are accepted only when active",
            org.name, org.state
        ),
    )))
}

/// The org-env key naming the config file the engine reads. It duplicates the
/// `orgs.config_path` column, and `create_org` keeps the two in agreement.
const ER_CONFIG_PATH_KEY: &str = "ER_CONFIG_PATH";

/// The role lattice (`auth.py` `ROLE_RANK`): the derived `Ord` ranks
/// `Viewer < Steward < Admin < Operator`, so a role check is `role >= minimum`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Viewer,
    Steward,
    Admin,
    Operator,
}

impl Role {
    #[must_use]
    fn as_str(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Steward => "steward",
            Role::Admin => "admin",
            Role::Operator => "operator",
        }
    }

    /// Parse a role as stored in the DB / resolved onto a principal.
    fn parse(s: &str) -> Option<Role> {
        match s {
            "viewer" => Some(Role::Viewer),
            "steward" => Some(Role::Steward),
            "admin" => Some(Role::Admin),
            "operator" => Some(Role::Operator),
            _ => None,
        }
    }

    /// Parse a role valid for an API key — operator is NOT mintable as a key
    /// (`api_keys.role` CHECK is admin/steward/viewer).
    fn parse_key_role(s: &str) -> Option<Role> {
        match Role::parse(s)? {
            Role::Operator => None,
            r => Some(r),
        }
    }
}

/// Constant-time byte equality (stands in for Python's `hmac.compare_digest`):
/// compares the full length regardless of where the first mismatch is. Lengths
/// here are fixed (operator token / 64-hex digest), so a length check leaks
/// nothing.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// An authenticated caller (`auth.py` `Principal`): the static operator token
/// resolves to `{actor: "operator", org: None, role: Operator}`; an
/// `erk_{key_id}_{secret}` API key resolves to that key's org + role. Auth
/// failures are a generic 401; authorization (scope / role) is a later `guard`.
pub struct Principal {
    pub actor: String,
    pub org: Option<String>,
    pub role: Role,
    /// The caller's W3C trace context, if it sent a well-formed one. Carried
    /// here because this is already the one thing extracted from headers on
    /// every authenticated request, so a handler that enqueues a job has the
    /// context in scope without new plumbing.
    ///
    /// Correlation only — never an authorization input. It is spoofable exactly
    /// as the acting-user header is, which is tolerable because nothing
    /// downstream makes a decision on a trace id; `forwarded_traceparent` in
    /// this module carries the full reasoning.
    pub trace_context: Option<String>,
}

impl Principal {
    /// This caller's job provenance: the recorded actor plus the trace context
    /// it arrived with. The one place a [`pg::Provenance`] is built from a
    /// request — everything else is [`pg::Provenance::default`] (no request) or
    /// [`pg::Provenance::actor`] (an internal caller that names itself).
    #[must_use]
    pub fn provenance(&self) -> pg::Provenance<'_> {
        pg::Provenance {
            created_by: Some(&self.actor),
            trace_context: self.trace_context.as_deref(),
        }
    }
}

/// A 401 with the given generic message (auth failures never leak specifics).
fn unauthorized(msg: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::UNAUTHORIZED, Json(json!({ "detail": msg })))
}

/// The header the BFF uses to name the human behind a request. It has been sent
/// on every forwarded call since the BFF was written — `proxy.ts` sets
/// `"x-acting-user": access.identity.user.email` — and its own comment states
/// the intended result: "erserver's audit_log records `user:<email> via key:…`".
/// Nothing here read it, so every human action was attributed to the service
/// credential instead. This is the receiving half.
const ACTING_USER_HEADER: &str = "x-acting-user";

/// The longest acting-user we will record. An email, not an essay; the value
/// lands in `audit_log.actor` and `assertions.created_by`.
const ACTING_USER_MAX: usize = 128;

/// The human named by [`ACTING_USER_HEADER`], if the header is present and
/// sane. `None` leaves the actor as the credential alone.
///
/// **This is attribution, never authorization.** `Principal.org` and
/// `Principal.role` keep coming solely from the bearer credential, so this
/// header cannot widen what a caller may do — only what the audit trail calls
/// them. That split is the whole safety property: were `role` to read this, the
/// header would be an impersonation vector.
///
/// The honest limit: anyone holding a valid key can set it, so attribution is
/// exactly as trustworthy as the key. It is still a strict improvement on
/// `key:<id>`, and because the credential is recorded ALONGSIDE the person
/// (`user:… via key:…`) the trail keeps its provenance — a forged name cannot
/// hide which credential carried the request. Making attribution unforgeable
/// needs a credential the tenant does not hold, which is the service-identity
/// work (#78), not this.
///
/// Rejected values are ignored rather than refused: a malformed header should
/// not fail an otherwise valid request, and falling back to the credential form
/// loses nothing relative to the previous behaviour.
fn forwarded_actor(parts: &Parts) -> Option<String> {
    let raw = parts.headers.get(ACTING_USER_HEADER)?.to_str().ok()?.trim();
    acceptable_actor(raw).then(|| raw.to_string())
}

/// Whether a trimmed acting-user is fit to record: printable, non-space ASCII,
/// bounded, and free of the two characters that would need escaping wherever the
/// actor is embedded.
///
/// Separate from [`forwarded_actor`] so the rule is testable without a header,
/// which matters because the `http` crate refuses to CONSTRUCT a header value
/// containing `\n` or `\r` at all — CRLF injection is already impossible one
/// layer below this, and the check here is defence in depth rather than the
/// only thing standing in the way.
fn acceptable_actor(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= ACTING_USER_MAX
        && raw
            .chars()
            .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
}

/// The W3C trace-context header. The BFF sends it so a job enqueued by a
/// request can be linked back to the click that asked for it; `jobs.trace_context`
/// stores it verbatim and the dispatcher starts the run's span as its child.
const TRACEPARENT_HEADER: &str = "traceparent";

/// A `traceparent` is exactly `00-<32 hex>-<16 hex>-<2 hex>` — 55 characters.
const TRACEPARENT_LEN: usize = 55;

/// The trace context named by [`TRACEPARENT_HEADER`], if present and well formed.
///
/// Spoofable, exactly as [`forwarded_actor`] is: any credential holder can send
/// any trace id. That is tolerable because a trace id is a correlation handle
/// and never an authorization input — nothing downstream makes a decision on it.
/// What a forged value can do is attach this run to someone else's trace, so the
/// durable attribution stays `created_by`/`audit_log` and this is only ever read
/// for linking.
///
/// Malformed values are ignored rather than refused, for the reason
/// [`forwarded_actor`] gives: a bad header should not fail an otherwise valid
/// request, and a null `trace_context` is exactly the pre-existing behaviour.
fn forwarded_traceparent(parts: &Parts) -> Option<String> {
    forwarded_traceparent_header(&parts.headers)
}

/// [`forwarded_traceparent`] over a bare header map.
///
/// Split out for [`telemetry::make_span`], which makes the request span a child
/// of this context and is handed a `&Request` rather than request `Parts`. One
/// function rather than two readings of the same header, because the span's
/// parent and the value stored on `jobs.trace_context` have to be the *same*
/// context — if one accepted a header the other rejected, the trace would break
/// somewhere other than where it appeared to.
pub(crate) fn forwarded_traceparent_header(headers: &axum::http::HeaderMap) -> Option<String> {
    let raw = headers.get(TRACEPARENT_HEADER)?.to_str().ok()?.trim();
    acceptable_traceparent(raw).then(|| raw.to_string())
}

/// Whether a trimmed `traceparent` is fit to store: the W3C level-1 shape, with
/// an all-zero trace or span id rejected (the spec calls both invalid) and
/// version `ff` rejected (the spec forbids it).
///
/// Separate from [`forwarded_traceparent`] so the rule is testable without a
/// header, which is the same reason [`acceptable_actor`] is split out. Future
/// versions are deliberately *not* accepted: a `01-` context may carry fields
/// whose meaning we would be guessing at, and storing one we cannot interpret is
/// worse than storing nothing.
fn acceptable_traceparent(raw: &str) -> bool {
    if raw.len() != TRACEPARENT_LEN {
        return false;
    }
    let mut fields = raw.split('-');
    let (Some(version), Some(trace_id), Some(span_id), Some(flags), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return false;
    };
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit());
    // Lowercase only: the spec requires it, and accepting mixed case would let
    // the same context arrive as two distinct strings.
    let lower = |s: &str| s.bytes().all(|b| !b.is_ascii_uppercase());
    hex(version, 2)
        && version == "00"
        && hex(trace_id, 32)
        && trace_id.bytes().any(|b| b != b'0')
        && hex(span_id, 16)
        && span_id.bytes().any(|b| b != b'0')
        && hex(flags, 2)
        && lower(raw)
}

/// Compose the recorded actor from the credential and the forwarded human.
/// `user:<email> via <credential>` is the format `proxy.ts` documents.
impl Principal {
    /// Record the resolved org and role on the request span (`http.server`,
    /// which declares both), and hand the principal back.
    ///
    /// Not the actor: it embeds the BFF's acting-user email, which no span may
    /// carry (`er.user.email` is `Pii::Never`). `audit_log` holds it, joined
    /// to the span by `trace_id`.
    fn on_request_span(self) -> Self {
        let span = tracing::Span::current();
        span.record("er.role", self.role.as_str());
        if let Some(org) = &self.org {
            span.record(er_span::attr::ORG, org.as_str());
        }
        self
    }
}

fn compose_actor(credential: &str, user: Option<String>) -> String {
    match user {
        Some(user) => format!("user:{user} via {credential}"),
        None => credential.to_string(),
    }
}

/// Marks a route whose handler reuses what key authentication fetched
/// ([`KeyAuth`]). Opt-in per route, so every other route still drops the
/// authenticating connection as soon as the key is checked (#1429).
#[derive(Clone, Copy)]
struct ReuseKeyAuth;

/// What key authentication already fetched, for a handler on a
/// [`ReuseKeyAuth`] route: the open Postgres connection and the key's org row.
/// Reconnecting and re-reading the org cost a second TLS handshake and a query
/// on every resolve (#1429).
#[derive(Clone)]
struct KeyAuth {
    client: std::sync::Arc<tokio_postgres::Client>,
    org: std::sync::Arc<pg::OrgDetail>,
    /// How long the key took to check, connection included.
    auth_ms: f64,
}

impl FromRequestParts<AppState> for Principal {
    type Rejection = (StatusCode, Json<Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let credential = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .map(str::trim);
        let Some(credential) = credential.filter(|c| !c.is_empty()) else {
            return Err(unauthorized("missing bearer credential"));
        };

        // The static operator token (constant-time), no DB touched.
        if !state.operator_token.is_empty()
            && ct_eq(credential.as_bytes(), state.operator_token.as_bytes())
        {
            return Ok(Principal {
                actor: compose_actor("operator", forwarded_actor(parts)),
                org: None,
                role: Role::Operator,
                trace_context: forwarded_traceparent(parts),
            }
            .on_request_span());
        }

        // Otherwise an API key: erk_<key_id>_<secret> (secret may contain '_',
        // so split at most twice, like Python's `split("_", 2)`).
        let parts3: Vec<&str> = credential.splitn(3, '_').collect();
        if parts3.len() != 3 || parts3[0] != "erk" {
            return Err(unauthorized("invalid credential"));
        }
        let (key_id, secret) = (parts3[1], parts3[2]);

        // Key auth requires the Postgres backend; without it there are no keys.
        let Some(dsn) = &state.dsn else {
            return Err(unauthorized("invalid credential"));
        };
        let authenticating = std::time::Instant::now();
        let client = pg::connect(dsn).await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "detail": format!("db connect: {e}") })),
            )
        })?;
        match pg::lookup_key(&client, key_id).await {
            Ok(Some((org_id, role, key_hash)))
                if ct_eq(key_hash.as_bytes(), pg::hash_secret(secret).as_bytes()) =>
            {
                // Principal.org carries the org NAME (the routing handle every
                // guard compares against); keys store the org's id.
                let org_row = match pg::get_org_by_id(&client, &org_id).await {
                    Ok(Some(o)) => o,
                    Ok(None) => return Err(unauthorized("invalid credential")),
                    Err(e) => {
                        return Err((
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(json!({ "detail": format!("db: {e}") })),
                        ));
                    }
                };
                let principal = Principal {
                    // Role and org come from the KEY, never from the header.
                    actor: compose_actor(&format!("key:{key_id}"), forwarded_actor(parts)),
                    org: Some(org_row.name.clone()),
                    role: Role::parse(&role).unwrap_or(Role::Viewer),
                    trace_context: forwarded_traceparent(parts),
                };
                if parts.extensions.get::<ReuseKeyAuth>().is_some() {
                    parts.extensions.insert(KeyAuth {
                        client: std::sync::Arc::new(client),
                        org: std::sync::Arc::new(org_row),
                        auth_ms: authenticating.elapsed().as_secs_f64() * 1000.0,
                    });
                }
                Ok(principal.on_request_span())
            }
            Ok(_) => Err(unauthorized("invalid credential")),
            Err(e) => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "detail": format!("db: {e}") })),
            )),
        }
    }
}

/// Authorize an org-scoped request (`auth.py` `Principal.require`): operator
/// bypasses; otherwise a principal whose org differs gets a 404 (scope errors
/// never enumerate orgs), and an in-scope principal below `minimum` gets a 403.
fn guard(p: &Principal, org: &str, minimum: Role) -> Result<(), (StatusCode, Json<Value>)> {
    if p.role == Role::Operator {
        return Ok(());
    }
    if p.org.as_deref() != Some(org) {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("no org '{org}'") })),
        ));
    }
    if p.role < minimum {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "detail": format!("requires {} role", minimum.as_str()) })),
        ));
    }
    Ok(())
}

/// Authorize an operator-only global surface (`auth.py` `operator_only`): plain
/// 403 for any non-operator (no org scoping involved).
fn operator_only(p: &Principal) -> Result<(), (StatusCode, Json<Value>)> {
    if p.role == Role::Operator {
        Ok(())
    } else {
        Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "detail": "requires operator role" })),
        ))
    }
}

/// Public: liveness (`GET /healthz`) — the only route that never
/// authenticates (§4.1).
///
/// Deliberately a literal: liveness answers "is this process wedged", and a
/// probe that fails on a *dependency* outage restarts a healthy pod and makes
/// the outage worse. Readiness is [`readyz`].
async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// Public: readiness (`GET /readyz`) — can this process actually serve?
///
/// The chart's readiness and startup probes read this; liveness keeps
/// [`healthz`]. Both used to point at `/healthz`, which is a static literal, so
/// a Postgres outage left the pod reporting ready while every `/v1` request
/// 500s — the pod stayed in the Service and kept taking traffic it could not
/// serve. This is the probe that answers the question readiness is asking.
///
/// Readiness carries `failureThreshold: 6` in the chart because of the 2 s
/// timeout below: dev Aurora sets `min_capacity = 0`, so the first probe after
/// an idle period times out while the cluster resumes, and at one replica a pod
/// leaving the Service is a hard 503 at the edge. Thirty seconds of consecutive
/// failure is the bar, not one. SIGTERM is different: the handler short-circuits
/// to `shutting-down` before touching the store, because no new work should start.
///
/// Anonymous, like `/healthz`: a probe has no credential. It therefore reports
/// only a boolean, the backing store and a reason class — never a DSN, a host
/// or an error chain. The endpoint is reachable from anywhere the pod is.
///
/// The three keys are always present, `reason` null when ready. An envelope
/// that changed shape with the outcome is what the generated
/// `frontend/src/lib/api/envelopes.json` ledger caught here, and it was worth
/// catching: a body whose keys depend on success is a body every consumer has
/// to branch on.
async fn readyz(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    if shutdown::is_terminating() {
        let store = if state.dsn.is_some() {
            "postgres"
        } else {
            "memory"
        };
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ready": false, "store": store, "reason": "shutting-down" })),
        );
    }
    // No DSN configured is the in-memory dev/test backend, which is ready by
    // construction. Reporting "not ready" there would break `make dev`.
    let Some(dsn) = state.dsn.clone() else {
        return (
            StatusCode::OK,
            Json(json!({ "ready": true, "store": "memory", "reason": null })),
        );
    };

    // A fresh connect, bounded: this runs every few seconds, so it must never
    // be the thing that hangs. connect-per-request is the house pattern
    // (`pg::connect`), so this is the same cost a real request pays.
    let probe = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        let client = pg::connect(&dsn).await?;
        client.simple_query("SELECT 1").await?;
        Ok::<(), er_pg_tls::Error>(())
    })
    .await;

    match probe {
        Ok(Ok(())) => (
            StatusCode::OK,
            Json(json!({ "ready": true, "store": "postgres", "reason": null })),
        ),
        Ok(Err(e)) => {
            // The chain goes to the log, where it is useful and access-controlled;
            // the response carries only the class.
            tracing::warn!(error = %errfmt::chain(&e), "readiness probe: control plane unreachable");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "ready": false, "store": "postgres", "reason": "control-plane" })),
            )
        }
        Err(_) => {
            tracing::warn!("readiness probe: control plane timed out");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(
                    json!({ "ready": false, "store": "postgres", "reason": "control-plane-timeout" }),
                ),
            )
        }
    }
}

/// An org being provisioned, with the admin key shown once: the body of
/// `POST /v1/orgs` when auto-provisioning is on (#864 batch 2). Each
/// struct below declares its fields in the order of the `json!` literal it
/// replaced, which is the order the envelope ledger records.
#[derive(Serialize, utoipa::ToSchema)]
struct OrgProvisioned {
    name: String,
    tenant: Option<String>,
    config_version: i64,
    state: &'static str,
    job_id: String,
    admin_key_id: String,
    admin_key: String,
}

/// `POST /v1/orgs` replayed for an org whose provisioning already finished:
/// the org as it is (#1732). Nothing was written, so no admin key is minted.
/// The first call's key was the one-time key, and a lost one is replaced by
/// issuing a new key, not by re-provisioning.
#[derive(Serialize, utoipa::ToSchema)]
struct OrgAlreadyProvisioned {
    name: String,
    tenant: Option<String>,
    /// The default dataset's active config version.
    config_version: Option<i64>,
    state: &'static str,
    /// The provision job that finished the org, when it was auto-provisioned.
    job_id: Option<String>,
}

/// An org registered without auto-provisioning: the other body of `POST /v1/orgs`.
#[derive(Serialize, utoipa::ToSchema)]
struct OrgCreated {
    name: String,
    /// What seeding the starter model did: `seeded` plus a reason or the version.
    starter_model: Value,
}

/// One org in the operator's registry: an item of `GET /v1/orgs`.
#[derive(Serialize, utoipa::ToSchema)]
struct OrgItem {
    id: String,
    name: String,
    state: String,
    active_config_version: Option<i64>,
    created_at: String,
}

impl From<pg::OrgSummary> for OrgItem {
    fn from(org: pg::OrgSummary) -> Self {
        Self {
            id: org.id,
            name: org.name,
            state: org.state,
            active_config_version: org.active_config_version,
            created_at: org.created_at,
        }
    }
}

/// An org's detail: the body of `GET /v1/orgs/{org}`.
#[derive(Serialize, utoipa::ToSchema)]
struct OrgView {
    id: String,
    name: String,
    state: String,
    active_config_version: Option<i64>,
    drop_root: Option<String>,
    resources: OrgResources,
}

impl From<pg::OrgDetail> for OrgView {
    fn from(org: pg::OrgDetail) -> Self {
        Self {
            resources: resources_of(&org.env),
            id: org.id,
            name: org.name,
            state: org.state,
            active_config_version: org.active_config_version,
            drop_root: org.drop_root,
        }
    }
}

/// The DuckDB knobs an org's env sets, each `null` when unset.
#[derive(Serialize, utoipa::ToSchema)]
struct OrgResources {
    duckdb_threads: Option<i64>,
    duckdb_memory_limit: Option<String>,
}

/// One dataset: the body of `GET`/`PATCH /v1/orgs/{org}/datasets/{ds}` and an
/// item of `GET /v1/orgs/{org}/datasets`.
#[derive(Serialize, utoipa::ToSchema)]
struct DatasetView {
    name: String,
    display_name: Option<String>,
    entity_type: String,
    state: String,
    active_config_version: Option<i64>,
    /// True for the founder tour's sample dataset (#1787): its records are
    /// left out of the org's record allowance, up to the bundled sample's
    /// size. Set at creation by the operator only.
    sample: bool,
    created_at: String,
    updated_at: String,
}

/// A dataset accepted for provisioning: `POST /v1/orgs/{org}/datasets` (202).
#[derive(Serialize, utoipa::ToSchema)]
struct DatasetProvisioning {
    name: String,
    state: &'static str,
    job_id: String,
}

/// A dataset created directly: `POST /v1/orgs/{org}/datasets` (201).
#[derive(Serialize, utoipa::ToSchema)]
struct DatasetCreated {
    name: String,
    state: &'static str,
}

/// Auto-provision a tenant from the declared profile (D8).
///
/// Synchronous half: derive the tenant's paths, record the org as
/// `provisioning`, land the starter config as version 1 and publish it, mint the
/// customer's one-time admin key, and enqueue the `provision` job that does the
/// slow work. Returns the shape the BFF and the Playwright mock already agree
/// on — `{name, tenant, config_version, state, job_id, admin_key, admin_key_id}`.
///
/// Why the split. The lake is created by the JOB, not here: creating a DuckLake
/// (or a Postgres catalog database) takes long enough that holding the request
/// open for it is the wrong shape, and the UI was built to poll — a progress
/// panel that waits for `provisioning` to become `active`, with a 180s budget in
/// the e2e spec. The state enum, the mock, the registry's `provision_job_id` and
/// that poller were all already here; only the server end was missing.
///
/// The admin key is returned ONCE and never stored in plaintext — `issue_key`
/// stores a hash, and this response is the only time the secret exists outside
/// the caller's hands.
///
/// `entity_type` is the founder's choice (#1721): it picks the starter config
/// and is the type the default dataset is born as.
async fn provision_org(
    principal: &Principal,
    dsn: &str,
    profile: &provision::Profile,
    name: &str,
    entity_type: er_config::EntityType,
) -> axum::response::Response {
    // Typed: an account workspace never inherits the shared env's person
    // engine settings (#1731).
    let plan = profile.plan_as(name, entity_type);
    // Read and vet the starter BEFORE touching the database: a missing or
    // unreadable template is an operator error, and discovering it after the org
    // row exists would leave a half-provisioned tenant behind.
    let starter = match starter_for(profile, entity_type) {
        Ok(starter) => starter,
        Err(r) => return *r,
    };
    let wanted = provision::entity_type_name(entity_type);

    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    // `POST /v1/orgs` may be replayed: an operator retrying a timed-out create,
    // a founder's "Try again". What a replay does depends on how far the first
    // call got, and every branch is decided before anything is written:
    //
    // - **no org**: the first call never committed, so this is the first call.
    // - **`active`**: provisioning finished. The org is answered AS IT IS (200,
    //   `OrgAlreadyProvisioned`), with no write at all (#1732). The replay used
    //   to step it back to `provisioning`, where nothing ever promotes it
    //   again because the provision job it re-enqueued had already succeeded.
    //   It also re-published the starter over the tenant's config, minted
    //   another admin key and rewrote the workspace.
    // - **`provisioning`**: a partial or failed first attempt, or one still in
    //   flight. The replay resumes it: the steps below are idempotent, a
    //   starter already published is not published again, a fresh admin key is
    //   issued (the first call's answer may never have arrived), and a
    //   provision job that FAILED is retried rather than handed back.
    // - **`suspended` / `purging`**: refused (409). Provisioning must not
    //   resurrect an org an operator stopped, nor mint a key for one being
    //   purged.
    //
    // A replay asking for the OTHER type is refused too: the default dataset's
    // type is fixed for its life, and re-publishing the other starter over it
    // would leave a config that every later publish refuses.
    match pg::get_org(&client, name).await {
        Ok(Some(existing)) => {
            match pg::get_dataset(&client, &existing.id, "default").await {
                Ok(Some(ds)) if ds.entity_type != wanted => {
                    return detail_err(
                        StatusCode::CONFLICT,
                        format!(
                            "org '{name}' already exists with a `{}` default dataset; it cannot \
                             be provisioned again as `{wanted}`",
                            ds.entity_type
                        ),
                    );
                }
                Ok(_) => {}
                Err(e) => return pg_err(e),
            }
            match existing.state.as_str() {
                "active" => return already_provisioned(&client, &plan, &existing).await,
                "provisioning" => {}
                other => {
                    return detail_err(
                        StatusCode::CONFLICT,
                        format!("org '{name}' is {other}; it cannot be provisioned again"),
                    );
                }
            }
        }
        Ok(None) => {}
        Err(e) => return pg_err(e),
    }
    let _ = pg::set_actor(&client, &principal.actor).await;

    let env = plan.env_json();
    if let Err(e) = pg::upsert_org_byo(
        &client,
        name,
        &plan.config_path.to_string_lossy(),
        &env,
        Some(&plan.drop_root.to_string_lossy()),
        // Auto-provisioning never turns auto-ingest on: a tenant provisioned
        // from a template has pointed us at no bucket, and inventing one would
        // have the poller reading object storage on its own initiative.
        None,
        None,
    )
    .await
    {
        return env_write_err(e);
    }
    // `upsert_byo` inserts `active`; a provisioned tenant is not usable until
    // its lake exists, so step it back to `provisioning` and let the job
    // promote it. Only a freshly inserted row is `active` here: a replay on an
    // active org returned above, and one on a provisioning org is a no-op.
    let _ = pg::set_org_state(&client, name, "provisioning", "active").await;

    let org_row = match pg::get_org(&client, name).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return detail_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "org vanished after upsert",
            );
        }
        Err(e) => return pg_err(e),
    };

    let StarterVersion {
        dataset_id,
        version,
        already_published,
    } = match stage_starter_version(&client, name, &org_row.id, &starter, &principal.actor).await {
        Ok(staged) => staged,
        Err(StarterSetupError::Database(e)) => return pg_err(e),
        Err(e) => return detail_err(StatusCode::INTERNAL_SERVER_ERROR, errfmt::chain(&e)),
    };
    if let Err(e) = provision::create_workspace(&plan, &starter.template) {
        return detail_err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    if !already_published
        && let Err(e) =
            pg::publish_config_version(&client, name, &dataset_id, version, Some("C"), true).await
    {
        return pg_err(e);
    }

    let (admin_key_id, admin_key) = match pg::issue_key(&client, &org_row.id, "admin").await {
        Ok(pair) => pair,
        Err(e) => return pg_err(e),
    };

    let job = match queue_provision(&client, &org_row.id, name, principal.provenance()).await {
        Ok(job) => job,
        Err(e) => return pg_err(e),
    };
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(name),
        None,
        "org.provision",
        &json!({
            "job_id": job.id,
            "mode": format!("{:?}", profile.mode).to_lowercase(),
            "entity_type": wanted,
        }),
    )
    .await;

    (
        StatusCode::CREATED,
        Json(OrgProvisioned {
            name: name.to_string(),
            tenant: plan.tenant,
            config_version: version,
            state: "provisioning",
            job_id: job.id,
            admin_key_id,
            admin_key,
        }),
    )
        .into_response()
}

/// The org's newest `provision` job, if it has one.
async fn latest_provision_job(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
) -> Result<Option<Job>, tokio_postgres::Error> {
    // Newest first; org-level jobs carry no dataset.
    Ok(pg::list_jobs(client, org_id)
        .await?
        .into_iter()
        .find(|j| j.kind == "provision" && j.dataset_id.is_none()))
}

/// The current provisioning attempt or one new attempt after a terminal failure.
async fn queue_provision(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    name: &str,
    provenance: pg::Provenance<'_>,
) -> Result<Job, tokio_postgres::Error> {
    let latest = latest_provision_job(client, org_id).await?;
    let idem = match latest {
        Some(job) if !matches!(job.state.as_str(), "failed" | "canceled") => return Ok(job),
        Some(failed) => format!("provision:{name}:after:{}", failed.id),
        None => format!("provision:{name}"),
    };
    pg::enqueue(
        client,
        org_id,
        None,
        "provision",
        0,
        Some(&idem),
        None,
        provenance,
    )
    .await
}

#[derive(Debug, thiserror::Error)]
enum StarterSetupError {
    #[error("creating the default dataset")]
    Dataset(#[from] pg::SchemaError),
    #[error("the default dataset cannot be read back")]
    MissingDataset,
    #[error(transparent)]
    Database(#[from] tokio_postgres::Error),
}

struct StarterVersion {
    dataset_id: String,
    version: i64,
    already_published: bool,
}

/// Converge the typed default dataset and stage the starter only if the
/// workspace did not already publish one.
async fn stage_starter_version(
    client: &impl tokio_postgres::GenericClient,
    org: &str,
    org_id: &str,
    starter: &Starter,
    actor: &str,
) -> Result<StarterVersion, StarterSetupError> {
    let kind = provision::entity_type_name(starter.config.entity_type);
    fixups::ensure_default_dataset_as(client, org, kind).await?;
    let dataset = er_entities::dataset::read::by_org_and_name(client, org_id, "default")
        .await?
        .into_iter()
        .next()
        .ok_or(StarterSetupError::MissingDataset)?;
    let version = match dataset.active_config_version {
        Some(v) => v,
        None => {
            pg::create_config_version(
                client,
                org_id,
                Some(&dataset.id),
                &starter.yaml,
                &config_hash(&starter.config),
                actor,
            )
            .await?
        }
    };
    Ok(StarterVersion {
        dataset_id: dataset.id,
        version,
        already_published: dataset.active_config_version.is_some(),
    })
}

/// The answer to a replay of `POST /v1/orgs` for an org that is already
/// active: read-only.
async fn already_provisioned(
    client: &tokio_postgres::Client,
    plan: &provision::Plan,
    org: &pg::OrgDetail,
) -> axum::response::Response {
    let config_version = match pg::get_dataset(client, &org.id, "default").await {
        Ok(ds) => ds.and_then(|d| d.active_config_version),
        Err(e) => return pg_err(e),
    };
    let job_id = match latest_provision_job(client, &org.id).await {
        Ok(job) => job.map(|j| j.id),
        Err(e) => return pg_err(e),
    };
    (
        StatusCode::OK,
        Json(OrgAlreadyProvisioned {
            name: org.name.clone(),
            tenant: plan.tenant.clone(),
            config_version,
            state: "active",
            job_id,
        }),
    )
        .into_response()
}

/// A starter config ready to provision from: where it came from, its text, and
/// the config it loads as.
struct Starter {
    template: std::path::PathBuf,
    yaml: String,
    config: Config,
}

/// The profile's starter for `entity_type`, read and vetted — or the refusal.
///
/// - **None configured for the type** is a 503 naming the variable, the same
///   answer an unconfigured profile gets: this deployment does not provision
///   that kind of workspace yet. Never a fallback to the other type's starter
///   — that fallback is exactly how a founder who chose accounts got people.
/// - **Unreadable, unloadable or invalid** is a 500: an operator error that
///   would strand every tenant provisioned from it.
/// - **A starter whose own `entity_type` disagrees with its slot** is a 500
///   too. Copied in, it would be a version 1 that contradicts its dataset,
///   which every later publish refuses.
fn starter_for(
    profile: &provision::Profile,
    entity_type: er_config::EntityType,
) -> Result<Starter, Box<axum::response::Response>> {
    let wanted = provision::entity_type_name(entity_type);
    let var = provision::template_var(entity_type);
    let Some(template) = profile.config_template_for(entity_type) else {
        return Err(Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!(
                "auto-provisioning has no starter config for `{wanted}` workspaces (set {var})"
            ),
        )));
    };
    let fail = |msg: String| Box::new(detail_err(StatusCode::INTERNAL_SERVER_ERROR, msg));
    let yaml = provision::starter_config(template).map_err(fail)?;
    let config = load_config_str(&yaml).map_err(|e| {
        fail(format!(
            "the starter config {} does not load: {}",
            template.display(),
            errfmt::chain(&e)
        ))
    })?;
    let declared = provision::entity_type_name(config.entity_type);
    if declared != wanted {
        return Err(fail(format!(
            "the starter config {} declares entity_type `{declared}` but is configured as the \
             `{wanted}` starter ({var})",
            template.display()
        )));
    }
    let problems = config_check::config_reference_problems(&config);
    if !problems.is_empty() {
        return Err(fail(format!(
            // Same correction as the publish path: these problems are no
            // longer only about column names.
            "the starter config {} is not valid: {}",
            template.display(),
            problems.join("; ")
        )));
    }
    Ok(Starter {
        template: template.to_path_buf(),
        yaml,
        config,
    })
}

/// Org-name rule from `OrgIn` (`api.py`): 1..=128 chars, first `[a-z0-9]`, rest
/// `[a-z0-9_-]`.
fn valid_org_name(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    let is_tail = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    let head_ok = bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit();
    head_ok && bytes.iter().all(|&b| is_tail(b))
}

#[derive(Deserialize)]
struct OrgIn {
    name: String,
    /// `person` (default) or `account`: what the org's default dataset
    /// resolves, fixed for its life, and so which starter config
    /// auto-provisioning copies in. Auto-provisioning only — a
    /// bring-your-own registration (`config_path`) refuses it.
    #[serde(default)]
    entity_type: Option<String>,
    #[serde(default)]
    config_path: Option<String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    drop_root: Option<String>,
    /// Auto-ingest (E9c): the bucket the dispatcher's poller watches. Absent
    /// leaves auto-ingest off, which is the behaviour every existing caller
    /// already has.
    #[serde(default)]
    s3_ingest_bucket: Option<String>,
    #[serde(default)]
    s3_ingest_prefix: Option<String>,
}

/// Operator: create an org (`POST /v1/orgs`). The bring-your-own-config path
/// (a `config_path` is given) upserts the org `active` and returns `{name}`.
/// The auto-provisioning path (no `config_path`) provisions from the declared
/// profile — the starter for the optional `entity_type` (`person` or
/// `account`, default `person`), which the default dataset is born as — and
/// answers 503 when no profile, or no starter for that type, is configured.
async fn create_org(
    principal: Principal,
    State(state): State<AppState>,
    Json(body): Json<OrgIn>,
) -> impl IntoResponse {
    if let Err(e) = operator_only(&principal) {
        return e.into_response();
    }
    if !valid_org_name(&body.name) {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "detail": format!("invalid org name '{}'", body.name) })),
        )
            .into_response();
    }
    // The founder's choice (#1721). Absent is `person`, which is what every
    // org was before the choice existed.
    let entity_type = match body.entity_type.as_deref() {
        None => er_config::EntityType::Person,
        Some(raw) => match provision::parse_entity_type(raw) {
            Some(t) => t,
            None => {
                return detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("entity_type must be 'person' or 'account', not '{raw}'"),
                );
            }
        },
    };
    // A bring-your-own registration names its own config and lake, and its
    // default dataset is converged from them; accepting a type here and not
    // applying it would discard what the caller believes they asked for.
    if body.entity_type.is_some() && body.config_path.is_some() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "entity_type applies to auto-provisioning; omit it when registering an org with \
             its own config_path",
        );
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let Some(config_path) = body.config_path.as_deref() else {
        // Auto mode: provision from the declared profile. Unconfigured is still
        // the 503 — that branch was the only behaviour until D8, and keeping it
        // means an operator who has not opted in sees no change.
        return match (&state.provision, &state.provision_error) {
            (Some(profile), _) => {
                provision_org(&principal, dsn, profile, &body.name, entity_type).await
            }
            // Switched on and misconfigured: say which variable, rather than
            // pretending provisioning is simply off.
            (None, Some(e)) => detail_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("auto-provisioning is misconfigured: {e}"),
            ),
            (None, None) => detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                "auto-provisioning not configured (set ER_PROVISION_MODE)",
            ),
        };
    };
    // `config_path` and `env.ER_CONFIG_PATH` name the same file and are stored
    // independently, which was a silent-failure footgun: publish writes the
    // YAML to the COLUMN (`write_config_file(&config_path, …)`) while every run
    // reads the path out of ENV (`env_str(env, "ER_CONFIG_PATH")` in the
    // dispatcher). Point them at different files and the tenant's publishes
    // succeed, the config studio shows the new version live, and not one run
    // ever reads it — the same shape as E10a's tier-C publish that rebuilt
    // against the model it was meant to replace.
    //
    // One source of truth, enforced here rather than hoped for: inject the path
    // when the caller omitted it, and refuse when they supplied a different one.
    // Refusing beats silently overriding — a caller who passed two different
    // paths believes something we would otherwise quietly discard.
    let mut env_map = body.env;
    match env_map.get(ER_CONFIG_PATH_KEY) {
        None => {
            env_map.insert(ER_CONFIG_PATH_KEY.to_string(), config_path.to_string());
        }
        Some(from_env) if from_env != config_path => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "config_path '{config_path}' and env.{ER_CONFIG_PATH_KEY} '{from_env}' must \
                     name the same file: publish writes to config_path and every run reads \
                     env.{ER_CONFIG_PATH_KEY}, so a mismatch means published configs never take \
                     effect"
                ),
            );
        }
        Some(_) => {}
    }
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let env = json!(env_map);
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::upsert_org_byo(
        &client,
        &body.name,
        config_path,
        &env,
        body.drop_root.as_deref(),
        body.s3_ingest_bucket.as_deref(),
        body.s3_ingest_prefix.as_deref(),
    )
    .await
    {
        Ok(()) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&body.name),
                None,
                "org.upsert",
                &json!({}),
            )
            .await;
            // The org's one dataset exists from its first moment rather than
            // at the next boot's convergence sweep.
            if let Err(e) = fixups::ensure_default_dataset_by_name(&client, &body.name).await {
                return detail_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("creating the default dataset: {e}"),
                );
            }
            let seeded = seed_starter_model(&client, &body.name, &env, &principal.actor).await;
            (
                StatusCode::CREATED,
                Json(OrgCreated {
                    name: body.name,
                    starter_model: seeded,
                }),
            )
                .into_response()
        }
        Err(e) => env_write_err(e),
    }
}

/// Seed the tenant's starter matching model into the registry from the model
/// file its env already points at, and activate it.
///
/// This is the matrix's "zero-config starter model" row, and it is deliberately
/// seeded from `ER_MODEL_PATH` rather than from a copy of the document: that is
/// the exact file the dispatcher used to read on every run, so a tenant created
/// after the registry exists scores against byte-identical settings to one
/// created before it. From here on, versions are managed through the API.
///
/// Best-effort by design. An org whose env names no model (or an unreadable
/// path) is still created — it simply has no registry model yet, and the
/// dispatcher falls back to the env file exactly as it always did. Returns what
/// happened, for the response body and the operator.
async fn seed_starter_model(
    client: &tokio_postgres::Client,
    org: &str,
    env: &Value,
    actor: &str,
) -> Value {
    let Some(path) = env.get("ER_MODEL_PATH").and_then(Value::as_str) else {
        return json!({ "seeded": false, "reason": "org env names no ER_MODEL_PATH" });
    };
    let Ok(model_json) = std::fs::read_to_string(path) else {
        return json!({ "seeded": false, "reason": format!("cannot read {path}") });
    };
    if dedupe_core::Settings::from_json_str(&model_json).is_err() {
        return json!({ "seeded": false, "reason": format!("{path} is not a loadable model") });
    }
    let Ok(Some(org_row)) = pg::get_org(client, org).await else {
        return json!({ "seeded": false, "reason": "org row not readable" });
    };
    // The starter model belongs to the org's one dataset, converged moments
    // earlier by the create-org handler.
    let Ok(Some(ds_id)) = pg::default_dataset_id(client, &org_row.id).await else {
        return json!({ "seeded": false, "reason": "the org has no default dataset yet" });
    };
    // `POST /v1/orgs` is an idempotent upsert, so a replay must not mint a
    // second version: versions auto-increment, which would otherwise make
    // re-registering an org silently accumulate identical models.
    match pg::list_model_versions(client, &ds_id).await {
        Ok(existing) if !existing.is_empty() => {
            return json!({
                "seeded": false,
                "reason": "the org already has model versions",
                "versions": existing.len(),
            });
        }
        Ok(_) => {}
        Err(e) => return json!({ "seeded": false, "reason": format!("{e}") }),
    }
    // The entity type the lake will resolve. No published config yet at
    // create-org time, so fall back to the env's declared type, then person.
    let entity_type = env
        .get("ER_ENTITY_TYPE")
        .and_then(Value::as_str)
        .unwrap_or("person");
    let provenance = json!({
        "origin": "seeded",
        "source_path": path,
        "model_version_env": env.get("ER_MODEL_VERSION"),
        "by": actor,
    });
    let ds = stamp_dataset(client, &org_row.id).await;
    let created = pg::create_model_version(
        client,
        &org_row.id,
        ds.as_deref(),
        pg::DEFAULT_MODEL_NAME,
        entity_type,
        &model_json,
        env.get("ER_MODEL_VERSION")
            .and_then(Value::as_str)
            .unwrap_or("v0001"),
        env.get("ER_TF_SNAPSHOT_ID").and_then(Value::as_str),
        &provenance,
        actor,
    )
    .await;
    match created {
        Ok(m) => {
            if let Err(e) = pg::activate_model_version(client, &ds_id, &m.id).await {
                return json!({ "seeded": false, "reason": format!("activate failed: {e}") });
            }
            json!({
                "seeded": true,
                "name": m.name,
                "version": m.version,
                "model_hash": m.model_hash,
            })
        }
        // A re-POST of the same org (the upsert path) already has its seed.
        Err(e) => json!({ "seeded": false, "reason": format!("{e}") }),
    }
}

/// `202` from `POST /v1/email`: queued for delivery. Deliberately empty.
#[derive(Serialize, utoipa::ToSchema)]
struct EmailAccepted {}

/// Operator: send one transactional email (`POST /v1/email`).
///
/// The BFF's only mail path (`frontend/src/lib/bff/relay.ts`), so the platform
/// keeps one transport and one template set. Operator-only because the BFF holds
/// the operator token and nothing else should be able to make this service send
/// mail to an arbitrary address.
///
/// The status codes matter to the caller, which treats failure as data:
/// **422** a template or parameter the caller got wrong — a real bug, fix the
/// call site; **503** this environment has no mail backend, which is the normal
/// state in dev and the case `relayEmail` turns into `false`; **502** the
/// transport rejected it. On success **202**: SES has accepted the message, and
/// delivery is its problem from there.
async fn send_email(
    principal: Principal,
    State(state): State<AppState>,
    Json(body): Json<mail::Message>,
) -> impl IntoResponse {
    if let Err(e) = operator_only(&principal) {
        return e.into_response();
    }
    if body.template == "website_contact" {
        return contact::queue_website_contact(&state, body.params).await;
    }
    if body.to.trim().is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "detail": "a recipient is required" })),
        )
            .into_response();
    }
    match state.mail.send(&body).await {
        Ok(()) => (StatusCode::ACCEPTED, Json(EmailAccepted {})).into_response(),
        Err(e @ mail::MailError::Invalid(_)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "detail": e.to_string() })),
        )
            .into_response(),
        Err(e @ mail::MailError::NotConfigured) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "detail": e.to_string() })),
        )
            .into_response(),
        Err(mail::MailError::Transport { .. }) => {
            // The recipient is deliberately absent from the log line: this runs
            // for password resets, so the address is the one thing worth not
            // writing down on every transport hiccup.
            tracing::error!(
                er.template = %body.template,
                "the email transport failed"
            );
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "detail": "the mail transport rejected the message" })),
            )
                .into_response()
        }
    }
}

/// Operator: list all orgs (`GET /v1/orgs`).
async fn list_orgs(principal: Principal, State(state): State<AppState>) -> impl IntoResponse {
    if let Err(e) = operator_only(&principal) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    match pg::list_orgs(&client).await {
        Ok(orgs) => {
            Json::<Vec<OrgItem>>(orgs.into_iter().map(OrgItem::from).collect()).into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Project the `resources` view out of an org's `env` map (`api.py`): the
/// DuckDB thread/memory knobs, each `null` when unset.
impl OrgResources {
    /// The `resources` view of an org's `env` map.
    fn of(env: &Value) -> Self {
        resources_of(env)
    }
}

fn resources_of(env: &Value) -> OrgResources {
    let threads = env
        .get("ER_DUCKDB_THREADS")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<i64>().ok());
    let memory = env
        .get("ER_DUCKDB_MEMORY_LIMIT")
        .and_then(Value::as_str)
        .map(str::to_string);
    OrgResources {
        duckdb_threads: threads,
        duckdb_memory_limit: memory,
    }
}

/// Viewer+: an org's detail (`GET /v1/orgs/{org}`), 404 if absent.
async fn get_org(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    match pg::get_org(&client, &org).await {
        Ok(Some(o)) => Json(OrgView {
            resources: resources_of(&o.env),
            id: o.id,
            name: o.name,
            state: o.state,
            active_config_version: o.active_config_version,
            drop_root: o.drop_root,
        })
        .into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("no org '{org}'") })),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

enum OrgTransition {
    Missing,
    Changed,
    Conflict,
}

async fn apply_org_transition(
    client: &impl tokio_postgres::GenericClient,
    actor: &str,
    org: &str,
    new_state: &str,
    expected: &str,
) -> Result<OrgTransition, tokio_postgres::Error> {
    if !pg::org_exists(client, org).await? {
        return Ok(OrgTransition::Missing);
    }
    if !pg::set_org_state(client, org, new_state, expected).await? {
        return Ok(OrgTransition::Conflict);
    }
    let action = if new_state == "suspended" {
        "org.suspend"
    } else {
        "org.resume"
    };
    pg::audit(client, actor, Some(org), None, action, &json!({})).await?;
    Ok(OrgTransition::Changed)
}

/// Transition an org's lifecycle state under an operator guard (the shared body
/// of suspend/resume): 404 if absent, 409 if not in `expected`.
async fn transition_org(
    principal: &Principal,
    state: &AppState,
    org: &str,
    new_state: &str,
    expected: &str,
    not_in_expected: &str,
) -> axum::response::Response {
    if let Err(e) = guard(principal, org, Role::Operator) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(error) => return pg_err(error),
    };
    match apply_org_transition(&tx, &principal.actor, org, new_state, expected).await {
        Ok(OrgTransition::Missing) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("no org '{org}'") })),
        )
            .into_response(),
        Err(e) => pg_err(e),
        Ok(OrgTransition::Changed) => {
            if let Err(error) = tx.commit().await {
                return pg_err(error);
            }
            (
                StatusCode::OK,
                Json(json!({ "name": org, "state": new_state })),
            )
                .into_response()
        }
        Ok(OrgTransition::Conflict) => (
            StatusCode::CONFLICT,
            Json(json!({ "detail": not_in_expected })),
        )
            .into_response(),
    }
}

/// Operator: suspend an active org (`POST /v1/orgs/{org}/suspend`; the Python
/// `{org}:suspend` action — a `/suspend` sub-path, per the matchit constraint).
async fn suspend_org(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    let msg = format!("org '{org}' is not active; only active orgs suspend");
    transition_org(&principal, &state, &org, "suspended", "active", &msg).await
}

/// Operator: resume a suspended org (`POST /v1/orgs/{org}/resume`).
async fn resume_org(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    let msg = format!("org '{org}' is not suspended; nothing to resume");
    transition_org(&principal, &state, &org, "active", "suspended", &msg).await
}

/// Resolve a dataset by its org row and name, or the scope-safe 404 (the same
/// shape a wrong org gets, so probing dataset names learns nothing).
async fn dataset_or_404(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
    ds: &str,
) -> Result<pg::DatasetDetail, Box<axum::response::Response>> {
    match pg::get_dataset(client, &org_row.id, ds).await {
        // A dataset being purged (#544) is gone to every tenant route.
        Ok(Some(row)) if row.state != "purging" => Ok(row),
        Ok(_) => Err(Box::new(
            (
                StatusCode::NOT_FOUND,
                Json(json!({ "detail": format!("no dataset '{ds}' in org '{}'", org_row.name) })),
            )
                .into_response(),
        )),
        Err(e) => Err(Box::new(pg_err(e))),
    }
}

/// The tenant-facing dataset shape. `env` and `config_path` stay server-side:
/// they are lake plumbing the engine reads, not product state.
impl From<&pg::DatasetDetail> for DatasetView {
    fn from(d: &pg::DatasetDetail) -> Self {
        Self {
            name: d.name.clone(),
            display_name: d.display_name.clone(),
            entity_type: d.entity_type.clone(),
            state: d.state.clone(),
            active_config_version: d.active_config_version,
            sample: d.sample,
            created_at: d.created_at.clone(),
            updated_at: d.updated_at.clone(),
        }
    }
}

/// The org's default-dataset id, as a best-effort stamp for org-scoped
/// writes. `None` on a read error as well as on a genuinely missing dataset,
/// deliberately: the column is nullable by design, the convergence sweep and
/// the backfill heal NULLs, and failing a whole request over a stamp the
/// schema does not require would invert the feature's priorities. The
/// dataset-scoped routes pass their resolved dataset instead of this.
async fn stamp_dataset(client: &tokio_postgres::Client, org_id: &str) -> Option<String> {
    pg::default_dataset_id(client, org_id).await.ok().flatten()
}

/// Dataset names the frontend's static path segments own; a dataset wearing
/// one would be unroutable in the app even though the API could serve it.
const RESERVED_DATASET_NAMES: &[&str] = &["datasets", "settings"];

/// Viewer+: an org's datasets (`GET /v1/orgs/{org}/datasets`).
async fn list_datasets_route(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::list_datasets(&client, &org_row.id).await {
        Ok(rows) => Json::<Vec<DatasetView>>(
            rows.iter()
                .filter(|d| d.state != "purging")
                .map(DatasetView::from)
                .collect(),
        )
        .into_response(),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
struct DatasetIn {
    name: String,
    #[serde(default)]
    display_name: Option<String>,
    /// `person` (default) or `account` — fixed at creation; publish and model
    /// activation enforce agreement from then on.
    #[serde(default)]
    entity_type: Option<String>,
    #[serde(default)]
    config_path: Option<String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    drop_root: Option<String>,
    #[serde(default)]
    s3_ingest_bucket: Option<String>,
    #[serde(default)]
    s3_ingest_prefix: Option<String>,
    /// `true` makes this the founder tour's sample dataset (#1787), whose
    /// records stay out of the allowance up to `SAMPLE_RECORDS`. Operator
    /// only, and only here: no route sets or clears it afterwards.
    #[serde(default)]
    sample: Option<bool>,
}

/// Admin+ (operator for a bring-your-own `config_path`): create a dataset
/// (`POST /v1/orgs/{org}/datasets`). With `name`, optional `display_name` and
/// `entity_type` (`person` or `account`, fixed for the dataset's life) the
/// server derives the lake, seeds the starter config as version 1 and returns
/// 202 with the `dataset_provision` job to poll; the dataset is usable once that
/// job succeeds. Supplying `config_path` (and the lake `env`, `drop_root` and
/// S3 fields) points the dataset at operator-managed paths and needs the
/// operator token; a tenant key sending them is refused. So does `sample:
/// true` (#1787): a sample dataset's records are free up to the bundled
/// sample's size, so a tenant able to flag one could mint free records.
async fn create_dataset(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<DatasetIn>,
) -> impl IntoResponse {
    create_dataset_with_access(principal, state, org, body, false, None).await
}

/// Both listeners provision through the same operation. Only the browser can
/// allow the fixed tour sample after verifying the session and tour flag.
async fn create_dataset_with_access(
    principal: Principal,
    state: AppState,
    org: String,
    body: DatasetIn,
    allow_tour_sample: bool,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    // BYO (an explicit config_path + lake env) stays operator-only: it can
    // point a dataset at arbitrary paths, which is operator power. The
    // auto-provisioning path derives everything, so a tenant admin may use it
    // — it is the create-dataset wizard's whole mechanism.
    let sample = body.sample == Some(true);
    if body.config_path.is_some() || (sample && !allow_tour_sample) {
        if let Err(e) = operator_only(&principal) {
            return e.into_response();
        }
    } else if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    if !valid_org_name(&body.name) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("invalid dataset name '{}'", body.name),
        );
    }
    if RESERVED_DATASET_NAMES.contains(&body.name.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("'{}' is a reserved dataset name", body.name),
        );
    }
    let entity_type = body.entity_type.as_deref().unwrap_or("person");
    let Some(typed) = provision::parse_entity_type(entity_type) else {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("entity_type must be 'person' or 'account', not '{entity_type}'"),
        );
    };
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let Some(config_path) = body.config_path.as_deref() else {
        // Auto mode: derive the dataset's lake from the provisioning profile,
        // create its workspace and starter config, insert the row
        // `provisioning`, and hand the slow half (the lake's first attach, the
        // activation) to the dataset_provision job — the same split as org
        // provisioning.
        let profile = match (&state.provision, &state.provision_error) {
            (Some(profile), _) => profile,
            (None, Some(e)) => {
                return detail_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("auto-provisioning is misconfigured: {e}"),
                );
            }
            (None, None) => {
                return detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "dataset auto-provisioning not configured (set ER_PROVISION_MODE); \
                     operators may pass config_path and the lake env instead",
                );
            }
        };
        let mut client = match connect_pg(dsn).await {
            Ok(c) => c,
            Err(r) => return *r,
        };
        let org_row = match org_or_404(&client, &org).await {
            Ok(row) => row,
            Err(r) => return *r,
        };
        if let Err(r) = refuse_unless_active(&org_row, "create a dataset") {
            return *r;
        }
        let duplicate = || {
            detail_err(
                StatusCode::CONFLICT,
                format!("dataset '{}' already exists in org '{org}'", body.name),
            )
        };
        match pg::get_dataset(&client, &org_row.id, &body.name).await {
            Ok(Some(_)) => return duplicate(),
            Ok(None) => {}
            Err(e) => return pg_err(e),
        }
        // The starter for the dataset's own type (#1721) — an account dataset
        // used to be seeded with the person starter, a v1 contradicting its
        // dataset. Vetted before anything is created.
        let Starter {
            yaml: starter,
            config: starter_config,
            ..
        } = match starter_for(profile, typed) {
            Ok(s) => s,
            Err(r) => return *r,
        };
        let starter_hash = config_hash(&starter_config);
        // Typed, for the reason `provision_org`'s plan is (#1731).
        let plan = profile.plan_dataset_as(&org, &body.name, typed);
        if let Err(e) = pg::set_actor(&client, &principal.actor).await {
            return pg_err(e);
        }
        let tx = match client.transaction().await {
            Ok(tx) => tx,
            Err(e) => return pg_err(e),
        };
        let ds_id = er_ids::new_v7();
        match er_entities::dataset::create::ensure(
            &tx,
            &ds_id,
            &org_row.id,
            &body.name,
            body.display_name.as_deref(),
            entity_type,
            &plan.config_path.to_string_lossy(),
            &plan.env_json(),
            Some(&plan.drop_root.to_string_lossy()),
            None,
            None,
            None,
            "provisioning",
        )
        .await
        {
            Ok(0) => return duplicate(),
            Ok(_) => {}
            Err(e) => return pg_err(e),
        }
        if sample {
            match pg::mark_sample(&tx, &ds_id, &org_row.id).await {
                Ok(true) => {}
                Ok(false) => {
                    return detail_err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "the dataset could not be marked as a sample",
                    );
                }
                Err(e) => return pg_err(e),
            }
        }
        let version = match pg::create_config_version(
            &tx,
            &org_row.id,
            Some(&ds_id),
            &starter,
            &starter_hash,
            &principal.actor,
        )
        .await
        {
            Ok(v) => v,
            Err(e) => return pg_err(e),
        };
        // Published on THIS dataset (#1671). This called the statement
        // directly with the ORG id in the dataset slot: two adjacent `&str`s,
        // so it compiled, matched no row, and the discarded row count hid it —
        // every auto-provisioned dataset's active starter stayed a draft with
        // no `published_at`. The shared helper is what the org path uses; it
        // repoints the dataset in the same call, and leaves the org's mirror
        // alone because this is never the default dataset.
        if let Err(e) =
            pg::publish_config_version(&tx, &org, &ds_id, version, Some("C"), false).await
        {
            return pg_err(e);
        }
        let idem = format!("dataset-provision:{org}:{}", body.name);
        let job = match pg::enqueue(
            &tx,
            &org_row.id,
            Some(&ds_id),
            "dataset_provision",
            0,
            Some(&idem),
            None,
            pg::Provenance::actor(&principal.actor),
        )
        .await
        {
            Ok(j) => j,
            Err(e) => return pg_err(e),
        };
        if let Err(e) = pg::audit(
            &tx,
            &principal.actor,
            Some(&org),
            Some(&body.name),
            "dataset.provision",
            &json!({
                "dataset": body.name,
                "entity_type": entity_type,
                "job_id": job.id,
                "sample": sample,
            }),
        )
        .await
        {
            return pg_err(e);
        }
        if let Some(audit) = staff_audit
            && let Err(error) = audit.record(&tx).await
        {
            return pg_err(error);
        }
        // Prepare the files before the job becomes visible. The unique insert
        // owns the name, so a retry after a rollback can replace its old starter.
        if let Err(e) = provision::prepare_workspace(&plan) {
            return detail_err(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
        if matches!(profile.mode, provision::Mode::Local)
            && let Err(e) = provision::create_local_lake(&plan)
        {
            return detail_err(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
        if let Err(e) = write_config_file(&plan.config_path.to_string_lossy(), &starter) {
            return detail_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("write dataset configuration: {e}"),
            );
        }
        if let Err(e) = tx.commit().await {
            return pg_err(e);
        }
        return (
            StatusCode::ACCEPTED,
            Json(DatasetProvisioning {
                name: body.name,
                state: "provisioning",
                job_id: job.id,
            }),
        )
            .into_response();
    };
    // The same one-source-of-truth rule create_org enforces: config_path and
    // env.ER_CONFIG_PATH must name the same file, because publish writes to the
    // column while every run reads the env.
    let mut env_map = body.env;
    match env_map.get(ER_CONFIG_PATH_KEY) {
        None => {
            env_map.insert(ER_CONFIG_PATH_KEY.to_string(), config_path.to_string());
        }
        Some(from_env) if from_env != config_path => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "config_path '{config_path}' and env.{ER_CONFIG_PATH_KEY} '{from_env}' must \
                     name the same file"
                ),
            );
        }
        Some(_) => {}
    }
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active(&org_row, "create a dataset") {
        return *r;
    }
    let env_json = json!(env_map);
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::create_dataset_byo(
        &client,
        &org_row.id,
        &body.name,
        body.display_name.as_deref(),
        entity_type,
        config_path,
        &env_json,
        body.drop_root.as_deref(),
        body.s3_ingest_bucket.as_deref(),
        body.s3_ingest_prefix.as_deref(),
    )
    .await
    {
        Ok(true) => {
            // The row is this request's own (`ensure` inserted it), so its id
            // read back by name is the one to flag.
            if sample {
                let flagged = match pg::get_dataset(&client, &org_row.id, &body.name).await {
                    Ok(Some(d)) => pg::mark_sample(&client, &d.id, &org_row.id).await,
                    Ok(None) => Ok(false),
                    Err(e) => Err(e),
                };
                match flagged {
                    Ok(true) => {}
                    Ok(false) => {
                        return detail_err(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "the dataset was created but could not be flagged as a sample",
                        );
                    }
                    Err(e) => return pg_err(e),
                }
            }
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                Some(&body.name),
                "dataset.create",
                &json!({ "dataset": body.name, "entity_type": entity_type, "sample": sample }),
            )
            .await;
            (
                StatusCode::CREATED,
                Json(DatasetCreated {
                    name: body.name,
                    state: "active",
                }),
            )
                .into_response()
        }
        Ok(false) => detail_err(
            StatusCode::CONFLICT,
            format!("dataset '{}' already exists in org '{org}'", body.name),
        ),
        Err(e) => env_write_err(e),
    }
}

/// Viewer+: one dataset's detail (`GET /v1/orgs/{org}/datasets/{ds}`).
async fn get_dataset_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => Json(DatasetView::from(&row)).into_response(),
        Err(r) => *r,
    }
}

/// Unknown fields are refused, not ignored: a `{"sample": true}` here is a
/// 422, so nobody can mistake a silent no-op for a flag that took (#1787).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DatasetPatch {
    /// The only mutable display field; `null` clears it. The `name` is the
    /// routing handle and never changes.
    display_name: Option<String>,
}

/// Admin: update a dataset's display fields (`PATCH /v1/orgs/{org}/datasets/{ds}`).
async fn update_dataset(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<DatasetPatch>,
) -> impl IntoResponse {
    rename_dataset(
        &principal,
        &state,
        &org,
        &ds,
        body.display_name.as_deref(),
        None,
    )
    .await
}

async fn rename_dataset(
    principal: &Principal,
    state: &AppState,
    org: &str,
    ds: &str,
    display_name: Option<&str>,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(principal, org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, org).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = dataset_or_404(&client, &org_row, ds).await {
        return *r;
    }
    let _ = pg::set_actor(&client, &principal.actor).await;
    let update = match staff_audit {
        Some(audit) => {
            async {
                let tx = client.transaction().await?;
                if pg::set_dataset_display_name(&tx, &org_row.id, ds, display_name).await? {
                    audit.record(&tx).await?;
                    tx.commit().await?;
                }
                Ok::<_, tokio_postgres::Error>(())
            }
            .await
        }
        None => pg::set_dataset_display_name(&client, &org_row.id, ds, display_name)
            .await
            .map(|_| ()),
    };
    if let Err(error) = update {
        return pg_err(error);
    }
    match dataset_or_404(&client, &org_row, ds).await {
        Ok(row) => Json(DatasetView::from(&row)).into_response(),
        Err(response) => *response,
    }
}

enum DatasetTransition {
    Suspend,
    Resume,
}

/// Transition a dataset's lifecycle state (the shared body of dataset
/// suspend/resume): scope-safe 404s, 409 if not in `expected`.
async fn transition_dataset(
    principal: &Principal,
    state: &AppState,
    org: &str,
    ds: &str,
    transition: DatasetTransition,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(principal, org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "org registry requires Postgres" })),
        )
            .into_response();
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, org).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = dataset_or_404(&client, &org_row, ds).await {
        return *r;
    }
    let _ = pg::set_actor(&client, &principal.actor).await;
    let (new_state, expected, not_in_expected, action) = match transition {
        DatasetTransition::Suspend => (
            "suspended",
            "active",
            format!("dataset '{ds}' is not active; only active datasets suspend"),
            "dataset.suspend",
        ),
        DatasetTransition::Resume => (
            "active",
            "suspended",
            format!("dataset '{ds}' is not suspended; nothing to resume"),
            "dataset.resume",
        ),
    };
    let update = match staff_audit {
        Some(audit) => {
            async {
                let tx = client.transaction().await?;
                let changed =
                    pg::set_dataset_state(&tx, &org_row.id, ds, new_state, expected).await?;
                if changed {
                    audit.record(&tx).await?;
                    tx.commit().await?;
                }
                Ok::<_, tokio_postgres::Error>(changed)
            }
            .await
        }
        None => pg::set_dataset_state(&client, &org_row.id, ds, new_state, expected).await,
    };
    match update {
        Ok(true) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(org),
                Some(ds),
                action,
                &json!({ "dataset": ds }),
            )
            .await;
            (
                StatusCode::OK,
                Json(json!({ "name": ds, "state": new_state })),
            )
                .into_response()
        }
        Ok(false) => (
            StatusCode::CONFLICT,
            Json(json!({ "detail": not_in_expected })),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// `DELETE` on a dataset or an org: the purge that was queued.
#[derive(Serialize, utoipa::ToSchema)]
struct PurgeQueued {
    /// The dataset or org name.
    name: String,
    /// Always `purging`: every route 404s it from now on.
    state: &'static str,
    /// The purge job. It may not run before `purge_after`.
    job_id: String,
    /// When the data is dropped, at the earliest — the end of the grace
    /// period. Until then an operator can withdraw the request.
    purge_after: String,
}

fn purge_after(seconds: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::seconds(seconds))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Admin: delete a dataset (`DELETE /v1/orgs/{org}/datasets/{ds}`, #544).
///
/// The dataset 404s immediately and its lake, data and files are dropped
/// after the grace period (`ER_PURGE_GRACE_HOURS`, default seven days), by a
/// `dataset_purge` job. The default dataset is refused: it is removed with its
/// org. Within the grace period an operator can withdraw the request by
/// cancelling the queued job; the job refuses to purge a dataset that is no
/// longer `purging`.
async fn delete_dataset(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "purge requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if ds == "default" {
        return detail_err(
            StatusCode::CONFLICT,
            "the default dataset is removed with its org, not on its own",
        );
    }
    let _ = pg::set_actor(&client, &principal.actor).await;
    let flipped = match pg::set_dataset_state(&client, &org_row.id, &ds, "purging", "active").await
    {
        Ok(true) => true,
        Ok(false) => {
            match pg::set_dataset_state(&client, &org_row.id, &ds, "purging", "suspended").await {
                Ok(f) => f,
                Err(e) => return pg_err(e),
            }
        }
        Err(e) => return pg_err(e),
    };
    if !flipped {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "dataset '{ds}' is {}; only an active or suspended dataset is deleted",
                d.state
            ),
        );
    }
    let job = match pg::enqueue_deferred(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "dataset_purge",
        Some(&format!("purge:dataset:{}", d.id)),
        None,
        state.purge_grace_seconds,
        principal.provenance(),
    )
    .await
    {
        Ok(j) => j,
        Err(e) => return pg_err(e),
    };
    let after = purge_after(state.purge_grace_seconds);
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        Some(&ds),
        "dataset.delete",
        &json!({ "dataset": ds, "job_id": job.id, "purge_after": after }),
    )
    .await;
    (
        StatusCode::ACCEPTED,
        Json(PurgeQueued {
            name: ds,
            state: "purging",
            job_id: job.id,
            purge_after: after,
        }),
    )
        .into_response()
}

/// Operator: purge an org (`DELETE /v1/orgs/{org}`, #544).
///
/// Every API key the org holds is revoked now; the org and all its datasets
/// 404 now; their lakes, data, workspace and catalog database are dropped
/// after the grace period by an `org_purge` job.
async fn delete_org(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Operator) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "purge requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let flipped = match pg::set_org_state(&client, &org, "purging", "active").await {
        Ok(true) => true,
        Ok(false) => match pg::set_org_state(&client, &org, "purging", "suspended").await {
            Ok(f) => f,
            Err(e) => return pg_err(e),
        },
        Err(e) => return pg_err(e),
    };
    if !flipped {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "org '{org}' is {}; only an active or suspended org is purged",
                org_row.state
            ),
        );
    }
    let revoked = match pg::revoke_all_keys(&client, &org_row.id).await {
        Ok(n) => n,
        Err(e) => return pg_err(e),
    };
    let job = match pg::enqueue_deferred(
        &client,
        &org_row.id,
        None,
        "org_purge",
        Some(&format!("purge:org:{}", org_row.id)),
        None,
        state.purge_grace_seconds,
        principal.provenance(),
    )
    .await
    {
        Ok(j) => j,
        Err(e) => return pg_err(e),
    };
    let after = purge_after(state.purge_grace_seconds);
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "org.purge",
        &json!({ "org": org, "job_id": job.id, "keys_revoked": revoked, "purge_after": after }),
    )
    .await;
    (
        StatusCode::ACCEPTED,
        Json(PurgeQueued {
            name: org,
            state: "purging",
            job_id: job.id,
            purge_after: after,
        }),
    )
        .into_response()
}

/// Admin: suspend an active dataset (`POST /v1/orgs/{org}/datasets/{ds}/suspend`).
async fn suspend_dataset(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    transition_dataset(
        &principal,
        &state,
        &org,
        &ds,
        DatasetTransition::Suspend,
        None,
    )
    .await
}

/// Admin: resume a suspended dataset (`POST /v1/orgs/{org}/datasets/{ds}/resume`).
async fn resume_dataset(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    transition_dataset(
        &principal,
        &state,
        &org,
        &ds,
        DatasetTransition::Resume,
        None,
    )
    .await
}

#[derive(Deserialize)]
struct ConfigIn {
    yaml: String,
}

/// 422 for an invalid config (`api.py`: `ConfigValidationError`). `er-config`'s
/// error renders a YAML line/col location, not a JSON pointer.
fn config_invalid(e: &er_config::ConfigError) -> (StatusCode, Json<Value>) {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "detail": format!("config error: {e}") })),
    )
}

/// Ordered source attribute and original header used on both sides of the mapping workflow.
#[derive(Debug, Deserialize, Serialize, utoipa::ToSchema)]
struct SourceColumnMapping {
    attribute: String,
    column: String,
}

/// A CSV source edit against the active configuration the customer reviewed.
#[derive(Deserialize, Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SourceDraftIn {
    /// Version active when this source was edited.
    base_version: i64,
    name: String,
    priority_rank: i64,
    record_id_column: String,
    updated_at_column: String,
    date_format: String,
    /// Canonical attribute and input header in ingest declaration order.
    mappings: Vec<SourceColumnMapping>,
}

fn source_draft_error(rejection: source_draft::Rejection) -> axum::response::Response {
    use source_draft::Rejection;

    match rejection {
        Rejection::Invalid(message) => detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
        Rejection::Conflict(message) => detail_err(StatusCode::CONFLICT, message),
        Rejection::Db(error) => pg_err(error),
        Rejection::RegistryUnavailable => config_registry_unavailable(),
        Rejection::MissingDataset => detail_err(StatusCode::NOT_FOUND, "dataset not found"),
        Rejection::Scope(response) => *response,
    }
}

/// Admin+: save a source mapping as a config draft against its reviewed active version
/// (`POST /v1/orgs/{org}/datasets/{ds}/source-drafts`).
async fn save_source_draft(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SourceDraftIn>,
) -> impl IntoResponse {
    source_draft_response(principal, state, org, ds, body, None).await
}

async fn source_draft_response(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    body: SourceDraftIn,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    match source_draft::persist(&principal, &state, &org, &ds, &body, audit).await {
        Ok((status, version, config_hash)) => (
            status,
            Json(ConfigDraftCreated {
                org,
                version,
                config_hash,
                state: "draft",
            }),
        )
            .into_response(),
        Err(rejection) => source_draft_error(rejection),
    }
}

/// A streamed CSV and a JSON review document in either part order.
struct ReviewedUpload<T> {
    parts: axum::extract::Multipart,
    review: std::marker::PhantomData<T>,
}

impl<S: Send + Sync, T> axum::extract::FromRequest<S> for ReviewedUpload<T> {
    type Rejection = axum::response::Response;
    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let parts = axum::extract::Multipart::from_request(request, state)
            .await
            .map_err(|_| {
                detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "send a multipart review and CSV file",
                )
            })?;
        Ok(Self {
            parts,
            review: std::marker::PhantomData,
        })
    }
}

/// Idempotency-Key is mandatory for operations that accept a durable command.
struct RequiredIdempotencyKey(String);
impl<S: Send + Sync> FromRequestParts<S> for RequiredIdempotencyKey {
    type Rejection = axum::response::Response;
    fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(match idempotency_key(&parts.headers) {
            Ok(Some(key)) => Ok(Self(key)),
            Ok(None) => Err(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Idempotency-Key is required",
            )),
            Err(response) => Err(*response),
        })
    }
}

/// An accepted activation and the live status of its training, rebuild and import.
#[derive(Serialize, utoipa::ToSchema)]
struct SourceActivationReceipt {
    id: String,
    source: String,
    config_version: i64,
    delivery_id: String,
    train_job_id: Option<String>,
    train_state: Option<String>,
    rebuild_job_id: Option<String>,
    rebuild_state: Option<String>,
    sample_job_id: String,
    sample_state: String,
    /// Set once the sample job has a pipeline run.
    run_id: Option<String>,
}
impl From<er_entities::source_activation::read::ByIdRow> for SourceActivationReceipt {
    fn from(row: er_entities::source_activation::read::ByIdRow) -> Self {
        Self {
            id: row.id,
            source: row.source,
            config_version: row.config_version,
            delivery_id: row.delivery_id,
            train_job_id: row.train_job_id,
            train_state: row.train_state,
            rebuild_job_id: row.rebuild_job_id,
            rebuild_state: row.rebuild_state,
            sample_job_id: row.sample_job_id,
            sample_state: row.sample_state,
            run_id: row.run_id,
        }
    }
}

// Storage and database errors can include deployment details. Return an error the
// client can act on and retain the full diagnostic at the failing operation.
fn activation_storage_error(status: StatusCode) -> axum::response::Response {
    match status {
        StatusCode::SERVICE_UNAVAILABLE | StatusCode::NOT_IMPLEMENTED => detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "Source activation is temporarily unavailable.",
        ),
        _ => detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The source activation request could not be completed.",
        ),
    }
}

fn activation_submit_error(error: axum::response::Response) -> axum::response::Response {
    match error.status() {
        StatusCode::PAYMENT_REQUIRED
        | StatusCode::FORBIDDEN
        | StatusCode::NOT_FOUND
        | StatusCode::CONFLICT
        | StatusCode::PAYLOAD_TOO_LARGE
        | StatusCode::UNPROCESSABLE_ENTITY => error,
        status => activation_storage_error(status),
    }
}

/// Admin+: accept a source mapping and its CSV as one durable operation
/// (`POST /v1/orgs/{org}/datasets/{ds}/source-activations`).
async fn activate_source(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    key: RequiredIdempotencyKey,
    upload: ReviewedUpload<SourceDraftIn>,
) -> impl IntoResponse {
    if let Err(error) = guard(&principal, &org, Role::Admin) {
        return error.into_response();
    }
    source_activation_response(principal, state, org, ds, key, None, upload).await
}

async fn source_activation_response(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    key: RequiredIdempotencyKey,
    browser: Option<source_activation::command::BrowserRequest<'_>>,
    upload: ReviewedUpload<SourceDraftIn>,
) -> axum::response::Response {
    match source_activation::command::submit(
        principal,
        state,
        org,
        ds,
        key.0,
        browser,
        upload.parts,
    )
    .await
    {
        Ok((row, replayed)) => {
            let mut headers = axum::http::HeaderMap::new();
            if replayed {
                headers.insert(
                    "Idempotent-Replayed",
                    axum::http::HeaderValue::from_static("true"),
                );
            }
            (
                StatusCode::ACCEPTED,
                headers,
                Json::<SourceActivationReceipt>(row.into()),
            )
                .into_response()
        }
        Err(error) => activation_submit_error(*error),
    }
}

/// Viewer+: recover an activation and the status of its work
/// (`GET /v1/orgs/{org}/datasets/{ds}/source-activations/{id}`).
async fn source_activation_status(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(error) = guard(&principal, &org, Role::Viewer) {
        return error.into_response();
    }
    match source_activation::command::inspect(state, org, ds, id).await {
        Ok(row) => Json::<SourceActivationReceipt>(row.into()).into_response(),
        Err(error) if error.status() == StatusCode::NOT_FOUND => *error,
        Err(error) => activation_storage_error(error.status()),
    }
}

/// Admin+: create a draft config version (`POST /v1/orgs/{org}/datasets/{ds}/config/versions`).
/// The YAML is structurally validated and hashed; the version is `max+1`.
async fn create_config_version(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<ConfigIn>,
) -> impl IntoResponse {
    save_config_version(&principal, &state, org, &ds, body, None).await
}

async fn save_config_version(
    principal: &Principal,
    state: &AppState,
    org: String,
    ds: &str,
    body: ConfigIn,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(principal, &org, Role::Admin) {
        return e.into_response();
    }
    let config = match load_config_str(&body.yaml) {
        Ok(c) => c,
        Err(e) => return config_invalid(&e).into_response(),
    };
    let hash = config_hash(&config);
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    let version = match staff_audit {
        Some(audit) => {
            async {
                let tx = client.transaction().await?;
                let version = pg::create_config_version(
                    &tx,
                    &org_row.id,
                    Some(d.id.as_str()),
                    &body.yaml,
                    &hash,
                    &principal.actor,
                )
                .await?;
                audit.record(&tx).await?;
                tx.commit().await?;
                Ok::<_, tokio_postgres::Error>(version)
            }
            .await
        }
        None => {
            pg::create_config_version(
                &client,
                &org_row.id,
                Some(d.id.as_str()),
                &body.yaml,
                &hash,
                &principal.actor,
            )
            .await
        }
    };
    match version {
        Ok(version) => (
            StatusCode::CREATED,
            Json(ConfigDraftCreated {
                org,
                version,
                config_hash: hash,
                state: "draft",
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// The model registry's wire projection. `model_json` is omitted from list
/// responses — it is the largest field by far and a list of twenty versions
/// would be mostly settings documents nobody asked for.
/// One model version in the registry, without its settings document.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct ModelSummary {
    id: String,
    name: String,
    version: i64,
    entity_type: String,
    model_hash: String,
    model_version_label: String,
    /// The comparator algorithm the document was trained with; null when the
    /// stored document does not parse.
    comparator_algorithm_version: Option<u32>,
    tf_snapshot_id: Option<String>,
    state: String,
    provenance: Value,
    created_by: String,
    /// RFC 3339, microseconds.
    activated_at: Option<String>,
    /// RFC 3339, microseconds.
    created_at: String,
}

/// `POST …/models/compile`: the compiled version and what the compiler decided.
#[derive(Serialize, utoipa::ToSchema)]
struct ModelCompiled {
    #[serde(flatten)]
    summary: ModelSummary,
    notes: Vec<String>,
}

/// `GET …/models/{name}/versions/{version}`: the version with its document and
/// per-field weights.
#[derive(Serialize, utoipa::ToSchema)]
struct ModelDetail {
    #[serde(flatten)]
    summary: ModelSummary,
    /// The stored settings document, as text.
    model_json: String,
    /// Per comparison level: m/u and the log-odds they imply. Null when the
    /// document does not parse.
    weights: Value,
}

impl From<&er_entities::matching_model::MatchingModel> for ModelSummary {
    fn from(m: &er_entities::matching_model::MatchingModel) -> Self {
        model_summary(m)
    }
}

fn model_summary(m: &er_entities::matching_model::MatchingModel) -> ModelSummary {
    // The recorded comparator algorithm version, derived from the stored
    // document the `model_weights` way rather than duplicated into a column,
    // so it cannot drift from what the engine loads. Absent in the document
    // reads as 1 — every pre-versioning model is a v1 model; an unparseable
    // document yields null, surfacing the corruption rather than hiding it.
    let comparator_algorithm_version =
        dedupe_core::settings::json::SettingsJson::from_json_str(&m.model_json)
            .ok()
            .map(|s| s.comparator_algorithm_version());
    ModelSummary {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version,
        entity_type: m.entity_type.clone(),
        model_hash: m.model_hash.clone(),
        model_version_label: m.model_version_label.clone(),
        comparator_algorithm_version,
        tf_snapshot_id: m.tf_snapshot_id.clone(),
        state: m.state.clone(),
        provenance: m.provenance.clone(),
        created_by: m.created_by.clone(),
        activated_at: m.activated_at.as_ref().map(pg::ts),
        created_at: pg::ts(&m.created_at),
    }
}

/// A model version's per-field weights: for each comparison, each level's
/// `m`/`u` probabilities and the log-odds they imply.
///
/// This is the matrix's "configurable field weights" surface. The engine has
/// always carried these numbers and could round-trip them, but nothing outside
/// it could read them — `grep m_probability` over the server and the frontend
/// returned nothing at all. Derived from the stored document rather than
/// duplicated into columns, so it cannot drift from what the engine loads.
fn model_weights(model_json: &str) -> Option<Value> {
    let settings = dedupe_core::settings::json::SettingsJson::from_json_str(model_json).ok()?;
    let comparisons: Vec<Value> = settings
        .comparisons
        .iter()
        .map(|c| {
            let levels: Vec<Value> = c
                .comparison_levels
                .iter()
                .map(|l| {
                    json!({
                        "label": l.label_for_charts,
                        "sql_condition": l.sql_condition,
                        "is_null_level": l.is_null_level,
                        "m_probability": l.m_probability,
                        "u_probability": l.u_probability,
                        // log2(m/u) is the weight the level contributes to a
                        // pair's score; shown so a reviewer can read the model
                        // without recomputing it.
                        "log2_bayes_factor": match (l.m_probability, l.u_probability) {
                            (Some(m), Some(u)) if u > 0.0 && m > 0.0 => Some((m / u).log2()),
                            _ => None,
                        },
                        "tf_adjustment_column": l.tf_adjustment_column,
                    })
                })
                .collect();
            json!({
                "output_column_name": c.output_column_name,
                "comparison_description": c.comparison_description,
                "levels": levels,
            })
        })
        .collect();
    Some(json!({
        "link_type": settings.link_type,
        "probability_two_random_records_match": settings.probability_two_random_records_match,
        "blocking_rules": settings.blocking_rules_to_generate_predictions,
        "comparisons": comparisons,
    }))
}

/// Admin+: compile the org's ACTIVE config into a new draft model version
/// (`POST /v1/orgs/{org}/datasets/{ds}/models:compile`).
///
/// This is the endpoint that makes the tenant-facing matching config mean
/// something. The `comparisons:` / `blocking:` blocks have always been
/// authored, validated at publish and hashed into `config_hash` — and never
/// read by anything that runs, because the SQL the engine executed came from a
/// model file on a disk the tenant cannot reach.
///
/// The result lands as a **draft**, like any other authored version: compiling
/// is not activating, so a config edit can never silently re-cluster a corpus.
/// The response carries the compiler's notes, which say what it decided that
/// the config did not state outright — most importantly that the parameters are
/// declared rather than trained.
async fn compile_model_version(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return model_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let config = match dataset_active_config(&client, &d).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let compiled = match er_compile::compile(&config) {
        Ok(c) => c,
        // A compile failure is the config author's to fix, and the message names
        // the comparison and the token.
        Err(e) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
    };
    let entity_type = if config.entity_type.is_person() {
        "person"
    } else {
        "account"
    };
    // The compiled model keeps the org's current stamp: it scores the same
    // corpus against the same frozen term-frequency snapshot, so changing the
    // label here would void the TF lookup.
    let label = org_row
        .env
        .get("ER_MODEL_VERSION")
        .and_then(Value::as_str)
        .unwrap_or("v0001")
        .to_string();
    let provenance = json!({
        "origin": "compiled",
        "from_config_version": org_row.active_config_version,
        "config_hash": config_hash(&config),
        "notes": compiled.notes,
        "by": principal.actor,
    });
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::create_model_version(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        pg::DEFAULT_MODEL_NAME,
        entity_type,
        &compiled.model_json,
        &label,
        org_row.env.get("ER_TF_SNAPSHOT_ID").and_then(Value::as_str),
        &provenance,
        &principal.actor,
    )
    .await
    {
        Ok(m) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "model.version.compile",
                &json!({ "name": m.name, "version": m.version, "model_hash": m.model_hash }),
            )
            .await;
            // Bound first: a flattened struct is named by turbofish, because
            // the envelope classifier refuses serde attributes at a constructor.
            let body = ModelCompiled {
                summary: model_summary(&m),
                notes: compiled.notes,
            };
            (StatusCode::CREATED, Json::<ModelCompiled>(body)).into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Viewer+: the tenant's model versions (`GET /v1/orgs/{org}/datasets/{ds}/models`), newest
/// version of each name first, plus which one is active.
async fn models_index(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return model_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::list_model_versions(&client, &d.id).await {
        Ok(rows) => {
            // `active` is a LIST, one entry per name. It used to be
            // `rows.iter().find(state == "active")` — a single row — which was
            // well defined only while activation was unique per org. Since it
            // became unique per (org, NAME), `find` returns whichever active row
            // the list happened to order first, so the field would name an
            // arbitrary member of an ensemble. Ordered by name for a stable
            // render; an ensemble's RUN order comes from the published config's
            // `models:` list, never from here.
            let mut active: Vec<&_> = rows.iter().filter(|m| m.state == "active").collect();
            active.sort_by(|a, b| a.name.cmp(&b.name));
            Json(json!({
                "items": rows.iter().map(model_summary).collect::<Vec<_>>(),
                "active": active
                    .iter()
                    .map(|m| json!({
                        "name": m.name,
                        "version": m.version,
                        "model_hash": m.model_hash,
                    }))
                    .collect::<Vec<_>>(),
            }))
            .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// The 501 for model-registry routes when no Postgres backend is configured.
fn model_registry_unavailable() -> axum::response::Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({ "detail": "model registry requires Postgres" })),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelVersionIn {
    /// The settings document. Validated by loading it through the engine's own
    /// parser, so an unusable model cannot be stored.
    model_json: String,
    /// The identity stamped onto rows this model scores. Required, not derived:
    /// it must agree with the term-frequency snapshot's `model_version`, and a
    /// guess that disagrees changes scores silently instead of failing.
    model_version_label: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    tf_snapshot_id: Option<String>,
    #[serde(default)]
    provenance: Option<Value>,
}

/// The evidence key prefixes every reader and `/resolve` depend on (#871).
/// `matched_fields`, the `matched_on` filter and the documented `evidence`
/// keys are derived by stripping exactly these, so a model that names its
/// columns otherwise would silently lose its explanations. The defaults are
/// the contract, so an upload that declares others is refused.
fn evidence_prefixes_are_the_contract(s: &dedupe_core::Settings) -> Result<(), String> {
    let wanted = [
        (
            "comparison_vector_value_column_prefix",
            &s.gamma_prefix,
            "gamma_",
        ),
        ("match_weight_column_prefix", &s.mw_prefix, "mw_"),
        (
            "term_frequency_adjustment_column_prefix",
            &s.tf_prefix,
            "tf_",
        ),
    ];
    let wrong: Vec<String> = wanted
        .iter()
        .filter(|(_, got, want)| got.as_str() != *want)
        .map(|(key, got, want)| format!("{key} is {got:?}, must be {want:?}"))
        .collect();
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "model_json uses non-default evidence prefixes, which the results contract does not support: {}",
            wrong.join("; ")
        ))
    }
}

/// Admin+: mint a new model version (`POST /v1/orgs/{org}/datasets/{ds}/models/versions`).
///
/// Versions are immutable — this is the only way a model changes, and it always
/// lands as a `draft`. Activation is a separate, explicit step so that uploading
/// a model can never silently re-cluster a tenant's corpus.
async fn create_model_version(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<ModelVersionIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    // Validate by loading it the way the engine will. A document that cannot be
    // parsed here would fail inside a dispatcher job later, where the only
    // symptom is a failed run.
    // `Settings::from_json_str` is exactly what the engine calls at run time.
    let settings = match dedupe_core::Settings::from_json_str(&body.model_json) {
        Ok(s) => s,
        Err(e) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("model_json is not a loadable model: {}", errfmt::chain(&e)),
            );
        }
    };
    if let Err(detail) = evidence_prefixes_are_the_contract(&settings) {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, detail);
    }
    let Some(dsn) = &state.dsn else {
        return model_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    // The entity type comes from the org's active config, not the caller: a
    // model scores against one canonical schema and the lake has exactly one.
    let entity_type = match dataset_active_config(&client, &d).await {
        Ok(c) => {
            if c.entity_type.is_person() {
                "person"
            } else {
                "account"
            }
        }
        Err(r) => return *r,
    };
    let name = body
        .name
        .as_deref()
        .unwrap_or(pg::DEFAULT_MODEL_NAME)
        .to_string();
    let provenance = body
        .provenance
        .unwrap_or_else(|| json!({ "origin": "uploaded", "by": principal.actor }));
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::create_model_version(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        &name,
        entity_type,
        &body.model_json,
        &body.model_version_label,
        body.tf_snapshot_id.as_deref(),
        &provenance,
        &principal.actor,
    )
    .await
    {
        Ok(m) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "model.version.create",
                &json!({ "name": m.name, "version": m.version, "model_hash": m.model_hash }),
            )
            .await;
            (StatusCode::CREATED, Json(ModelSummary::from(&m))).into_response()
        }
        // Versions are allocated max+1 per (dataset, name), so the unique key
        // can only refuse a concurrent upload that took the same number. That
        // is the caller's retry, not a server fault, and the raw constraint
        // text is not a contract (#1444).
        Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => {
            detail_err(
                StatusCode::CONFLICT,
                "a concurrent upload took this model version; retry",
            )
        }
        Err(e) => pg_err(e),
    }
}

/// Viewer+: one model version with its document and weights
/// (`GET /v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}`).
async fn get_model_version(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, name, version)): Path<(String, String, String, i64)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return model_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::model_version(&client, &d.id, &name, version).await {
        Ok(Some(m)) => {
            let body = ModelDetail {
                summary: model_summary(&m),
                weights: model_weights(&m.model_json).unwrap_or(Value::Null),
                model_json: m.model_json,
            };
            Json::<ModelDetail>(body).into_response()
        }
        Ok(None) => detail_err(
            StatusCode::NOT_FOUND,
            format!("no model version {name}/{version}"),
        ),
        Err(e) => pg_err(e),
    }
}

/// Precision, recall, F1 and accuracy from a confusion matrix, or `Null` for any
/// ratio whose denominator is zero.
///
/// Null rather than `0.0`, which is O7a's rule and matters more here than on a
/// dashboard tile: a precision of 0.0 says "the model got every positive wrong",
/// while a null says "it made no positive predictions on this label set". Those
/// are opposite conclusions and a steward acts differently on each.
/// A confusion matrix and its rates; a rate is null when its denominator is 0.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct ConfusionMetrics {
    tp: u64,
    fp: u64,
    #[serde(rename = "fn")]
    fn_: u64,
    tn: u64,
    precision: Option<f64>,
    recall: Option<f64>,
    /// Null when either precision or recall is, rather than 0.
    f1: Option<f64>,
    accuracy: Option<f64>,
}

/// One step of the precision/recall trade-off curve.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct CurvePoint {
    #[serde(flatten)]
    metrics: ConfusionMetrics,
    threshold: f64,
}

/// Which labels the evaluation could and could not use.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct EvaluationCounts {
    labels_for_version: usize,
    evaluable: usize,
    no_score: usize,
    not_a_verdict: usize,
}

/// A model version scored against the tenant's own labels.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct LabelEvaluation {
    model_version_label: String,
    threshold: f64,
    counts: EvaluationCounts,
    overall: ConfusionMetrics,
    /// Per label origin that has any evaluable label.
    by_origin: std::collections::BTreeMap<String, ConfusionMetrics>,
    curve: Vec<CurvePoint>,
}

/// `GET …/models/{name}/versions/{version}/evaluation`.
#[derive(Serialize, utoipa::ToSchema)]
struct ModelEvaluation {
    #[serde(flatten)]
    evaluation: LabelEvaluation,
    name: String,
    version: i64,
    state: String,
}

fn confusion_metrics(tp: u64, fp: u64, fn_: u64, tn: u64) -> ConfusionMetrics {
    let ratio = |num: u64, den: u64| -> Option<f64> {
        if den == 0 {
            None
        } else {
            Some(num as f64 / den as f64)
        }
    };
    let precision = ratio(tp, tp + fp);
    let recall = ratio(tp, tp + fn_);
    // F1 needs both halves; it is null when either is, rather than 0.
    let f1 = match (precision, recall) {
        (Some(p), Some(r)) if p + r > 0.0 => Some(2.0 * p * r / (p + r)),
        _ => None,
    };
    ConfusionMetrics {
        tp,
        fp,
        fn_,
        tn,
        precision,
        recall,
        f1,
        accuracy: ratio(tp + tn, tp + fp + fn_ + tn),
    }
}

/// The confusion matrix over `labels` at `threshold`, as `(tp, fp, fn, tn)`.
fn confusion_at(
    labels: &[&er_entities::pair_label::PairLabel],
    threshold: f64,
) -> (u64, u64, u64, u64) {
    let mut counts = (0u64, 0u64, 0u64, 0u64);
    for l in labels {
        // Only evaluable rows reach here, so the score is present.
        let predicted_match = l.score_at_label.unwrap_or(f64::NEG_INFINITY) >= threshold;
        match (l.verdict.as_str(), predicted_match) {
            ("match", true) => counts.0 += 1,
            ("no_match", true) => counts.1 += 1,
            ("match", false) => counts.2 += 1,
            ("no_match", false) => counts.3 += 1,
            _ => {}
        }
    }
    counts
}

/// How one model version scored against the labels collected under it.
///
/// **The version is identified by its `model_version_label`, not its integer
/// version**, because that is what the scoring pass stamps onto
/// `match_scores.model_version` and what the labelling queue hands the client to
/// echo back. Filtering on the integer would match nothing and report an honest
/// but useless "0 labels".
///
/// Only labels carrying the score *that version* produced are evaluable
/// (`model_version` matches and `score_at_label` is present) — which is the
/// whole reason `score_at_label` is a column: its own description says it exists
/// "so a later accuracy pass can tell what the model thought at the time rather
/// than what it thinks now". A label recorded with no score in front of the
/// labeller (every `reviewer`-origin label, by construction) carries no
/// prediction and cannot be scored against any threshold.
///
/// Evaluating version B against labels collected under version A is deliberately
/// **not** attempted. It would mean re-scoring those pairs with B, which needs
/// the lake and the model bytes — that belongs with a training/evaluation job,
/// not a read endpoint, and silently mixing A's scores into B's metrics would be
/// worse than declining.
fn label_evaluation(
    labels: &[er_entities::pair_label::PairLabel],
    model_version_label: &str,
    threshold: f64,
) -> LabelEvaluation {
    let for_version: Vec<&er_entities::pair_label::PairLabel> = labels
        .iter()
        .filter(|l| l.model_version.as_deref() == Some(model_version_label))
        .collect();
    let is_verdict =
        |l: &er_entities::pair_label::PairLabel| l.verdict == "match" || l.verdict == "no_match";
    let evaluable: Vec<&er_entities::pair_label::PairLabel> = for_version
        .iter()
        .copied()
        .filter(|l| l.score_at_label.is_some() && is_verdict(l))
        .collect();

    // Reported beside the metrics, never silently dropped: a figure computed
    // over three labels has to be distinguishable from one over three hundred.
    let excluded = EvaluationCounts {
        labels_for_version: for_version.len(),
        evaluable: evaluable.len(),
        no_score: for_version
            .iter()
            .filter(|l| l.score_at_label.is_none())
            .count(),
        not_a_verdict: for_version.iter().filter(|l| !is_verdict(l)).count(),
    };

    let (tp, fp, fn_, tn) = confusion_at(&evaluable, threshold);
    let mut by_origin = std::collections::BTreeMap::new();
    for origin in ["human", "reviewer", "llm"] {
        let subset: Vec<&er_entities::pair_label::PairLabel> = evaluable
            .iter()
            .copied()
            .filter(|l| l.origin == origin)
            .collect();
        if subset.is_empty() {
            continue;
        }
        let (tp, fp, misses, tn) = confusion_at(&subset, threshold);
        by_origin.insert(origin.to_string(), confusion_metrics(tp, fp, misses, tn));
    }

    // The trade-off curve, computed exactly at each step rather than from a
    // histogram: every label is already in memory, so there is no reason to
    // approximate at bucket edges.
    let curve: Vec<CurvePoint> = (0..=20)
        .map(|i| {
            let cut = f64::from(i) / 20.0;
            let (tp, fp, misses, tn) = confusion_at(&evaluable, cut);
            CurvePoint {
                metrics: confusion_metrics(tp, fp, misses, tn),
                threshold: cut,
            }
        })
        .collect();

    LabelEvaluation {
        model_version_label: model_version_label.to_string(),
        threshold,
        counts: excluded,
        overall: confusion_metrics(tp, fp, fn_, tn),
        by_origin,
        curve,
    }
}

/// The query parameters of `model_version_evaluation`.
#[derive(Debug, Clone, Default, Deserialize)]
struct ModelVersionEvaluationQuery {
    /// The cut to evaluate at (0–1); the configured auto-merge threshold when omitted.
    threshold: Option<String>,
}

/// Viewer+: how a model version scored against its own labels
/// (`GET /v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}/evaluation`).
///
/// Answers "can I trust this version" with the tenant's own verdicts rather than
/// a number from training. `?threshold=` overrides the org's configured
/// auto-merge threshold, which is the default because that is the cut the product
/// actually acts on.
async fn model_version_evaluation(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, name, version)): Path<(String, String, String, i64)>,
    Query(params): Query<ModelVersionEvaluationQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "evaluation requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let model = match pg::model_version(&client, &d.id, &name, version).await {
        Ok(Some(m)) => m,
        Ok(None) => {
            return detail_err(
                StatusCode::NOT_FOUND,
                format!("no model version {name}/{version}"),
            );
        }
        Err(e) => return pg_err(e),
    };
    let threshold = match read::parse_f64(params.threshold.as_deref()) {
        Some(t) if (0.0..=1.0).contains(&t) => t,
        Some(_) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "threshold must be between 0 and 1",
            );
        }
        None => match org_active_config(&client, &org_row).await {
            Ok(c) => c.thresholds.auto_merge,
            Err(r) => return *r,
        },
    };
    let labels = match er_entities::pair_label::read::all(&client, &d.id).await {
        Ok(l) => l,
        Err(e) => return pg_err(e),
    };
    let body = ModelEvaluation {
        evaluation: label_evaluation(&labels, &model.model_version_label, threshold),
        name,
        version,
        state: model.state,
    };
    Json::<ModelEvaluation>(body).into_response()
}

/// Admin+: activate a model version
/// (`POST /v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}/activate`).
///
/// Activation is explicit and recorded, because it decides what the next run
/// scores against — the thing DataGroomr avoids by pinning old models rather
/// than letting a model change re-cluster silently.
async fn activate_model_version(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, name, version)): Path<(String, String, String, i64)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return model_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let target = match pg::model_version(&client, &d.id, &name, version).await {
        Ok(Some(m)) => m,
        Ok(None) => {
            return detail_err(
                StatusCode::NOT_FOUND,
                format!("no model version {name}/{version}"),
            );
        }
        Err(e) => return pg_err(e),
    };
    // A model scores one canonical schema; activating the other entity type's
    // model against this lake would produce SQL referring to columns that do
    // not exist, discovered inside a run.
    let configured = match org_active_config(&client, &org_row).await {
        Ok(c) => {
            if c.entity_type.is_person() {
                "person"
            } else {
                "account"
            }
        }
        Err(r) => return *r,
    };
    if target.entity_type != configured {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "model {name}/{version} is a {} model but this org resolves {configured} entities",
                target.entity_type
            ),
        );
    }
    let _ = pg::set_actor(&client, &principal.actor).await;
    if let Err(e) = pg::activate_model_version(&client, &d.id, &target.id).await {
        return pg_err(e);
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "model.version.activate",
        &json!({ "name": name, "version": version, "model_hash": target.model_hash }),
    )
    .await;
    Json(json!({
        "name": name,
        "version": version,
        "state": "active",
        "model_hash": target.model_hash,
    }))
    .into_response()
}

/// The 501 for config routes when no Postgres backend is configured.
fn config_registry_unavailable() -> axum::response::Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({ "detail": "config registry requires Postgres" })),
    )
        .into_response()
}

/// Viewer+: list an org's config versions, newest first
/// (`GET /v1/orgs/{org}/datasets/{ds}/config/versions`), with no `yaml` body.
async fn list_config_versions(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::list_config_versions(&client, &d.id).await {
        Ok(rows) => {
            Json::<Vec<ConfigVersionItem>>(rows.iter().map(ConfigVersionItem::from).collect())
                .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Parse a `{version}` path segment to the stored integer, or `None`.
fn parse_version(s: &str) -> Option<i64> {
    s.parse::<i64>().ok()
}

/// Viewer+: one config version with its `yaml`
/// (`GET /v1/orgs/{org}/datasets/{ds}/config/versions/{version}`), 404 if absent.
async fn get_config_version(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, version)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(version) = parse_version(&version) else {
        return config_version_missing(&org, &version).into_response();
    };
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::get_config_version(&client, &d.id, version).await {
        Ok(Some(d)) => Json(ConfigVersionView::from(&d)).into_response(),
        Ok(None) => config_version_missing(&org, &version.to_string()).into_response(),
        Err(e) => pg_err(e),
    }
}

/// The 404 body for a missing config version.
fn config_version_missing(org: &str, version: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "detail": format!("no config version {version} for org '{org}'") })),
    )
}

/// JSON of a full config-version detail.
/// One config version with its YAML body.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct ConfigVersionView {
    version: i64,
    yaml: String,
    config_hash: String,
    /// `draft`, `published` or `superseded`.
    state: String,
    /// The rebuild tier the publish chose; null until published.
    tier: Option<String>,
    created_by: String,
    created_at: String,
    published_at: Option<String>,
}

impl From<&pg::ConfigVersionDetail> for ConfigVersionView {
    fn from(d: &pg::ConfigVersionDetail) -> Self {
        Self {
            version: d.version,
            yaml: d.yaml.clone(),
            config_hash: d.config_hash.clone(),
            state: d.state.clone(),
            tier: d.tier.clone(),
            created_by: d.created_by.clone(),
            created_at: d.created_at.clone(),
            published_at: d.published_at.clone(),
        }
    }
}

/// One config version in the history list: the view without its YAML.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct ConfigVersionItem {
    version: i64,
    config_hash: String,
    state: String,
    tier: Option<String>,
    created_by: String,
    created_at: String,
    published_at: Option<String>,
}

impl From<&pg::ConfigVersionRow> for ConfigVersionItem {
    fn from(r: &pg::ConfigVersionRow) -> Self {
        Self {
            version: r.version,
            config_hash: r.config_hash.clone(),
            state: r.state.clone(),
            tier: r.tier.clone(),
            created_by: r.created_by.clone(),
            created_at: r.created_at.clone(),
            published_at: r.published_at.clone(),
        }
    }
}

/// `POST …/config/versions`: the draft just stored.
#[derive(Serialize, utoipa::ToSchema)]
struct ConfigDraftCreated {
    org: String,
    version: i64,
    config_hash: String,
    /// Always `draft`.
    state: &'static str,
}

/// `POST …/config/versions/{version}/publish`: what the publish changed and
/// queued.
#[derive(Serialize, utoipa::ToSchema)]
struct ConfigPublished {
    org: String,
    version: i64,
    /// The rebuild tier the changed blocks required.
    tier: Option<String>,
    changed_blocks: Vec<String>,
    /// The rebuild jobs the tier queued, in order.
    jobs_enqueued: Vec<String>,
    published_by: String,
    /// What the latest profile says about the config that just went live:
    /// advice, never a refusal.
    advisories: Vec<String>,
}

/// Get the immutable version named by this dataset's own active pointer.
async fn published_dataset_config(
    state: &AppState,
    org: &str,
    ds: &str,
) -> Result<
    (
        tokio_postgres::Client,
        pg::DatasetDetail,
        pg::ConfigVersionDetail,
    ),
    Box<axum::response::Response>,
> {
    let dsn = state
        .dsn
        .as_deref()
        .ok_or_else(|| Box::new(config_registry_unavailable()))?;
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    let dataset = dataset_or_404(&client, &org_row, ds).await?;
    let missing = || Box::new(detail_err(StatusCode::NOT_FOUND, "no published config"));
    let active = dataset.active_config_version.ok_or_else(missing)?;
    let version = pg::get_config_version(&client, &dataset.id, active)
        .await
        .map_err(|error| Box::new(pg_err(error)))?
        .ok_or_else(missing)?;
    Ok((client, dataset, version))
}

/// Viewer+: the org's active (published) config (`GET /v1/orgs/{org}/datasets/{ds}/config`),
/// 404 if nothing is published.
async fn active_config(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    match published_dataset_config(&state, &org, &ds).await {
        Ok((_, _, version)) => Json(ConfigVersionView::from(&version)).into_response(),
        Err(response) => *response,
    }
}

#[derive(Serialize, utoipa::ToSchema)]
struct ConfiguredSource {
    name: String,
    /// Latest durable activation for this source, available after a new session signs in.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_activation_id: Option<String>,
    #[schema(required = true)]
    priority_rank: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
struct ConfiguredSources {
    config_version: i64,
    sources: Vec<ConfiguredSource>,
    /// Lowest available positive priority rank in this version.
    next_priority_rank: i64,
}

/// Viewer+: list configured sources in declaration order and suggest a free priority rank
/// (`GET /v1/orgs/{org}/datasets/{ds}/sources`).
async fn configured_sources(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(error) = guard(&principal, &org, Role::Viewer) {
        return error.into_response();
    }
    let (client, dataset, active) = match published_dataset_config(&state, &org, &ds).await {
        Ok(active) => active,
        Err(response) => return *response,
    };
    let mut activations: std::collections::HashMap<_, _> =
        match er_entities::source_activation::read::latest_for_sources(
            &client,
            &dataset.org_id,
            &dataset.id,
        )
        .await
        {
            Ok(rows) => rows.into_iter().map(|row| (row.source, row.id)).collect(),
            Err(error) => return pg_err(error),
        };
    // Keep the source declaration order and the existing browser treatment
    // of an absent rank. This projection needs no other config fields.
    let doc = serde_norway::from_str::<serde_norway::Value>(&active.yaml).unwrap_or_default();
    let sources: Vec<_> = doc["sources"]
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(key, source)| {
            let name = key.as_str()?;
            Some(ConfiguredSource {
                last_activation_id: activations.remove(name),
                name: name.to_owned(),
                priority_rank: source["priority_rank"].as_i64(),
            })
        })
        .collect();
    let used: std::collections::BTreeSet<_> =
        sources.iter().filter_map(|s| s.priority_rank).collect();
    let mut next_priority_rank = 1;
    while used.contains(&next_priority_rank) {
        next_priority_rank += 1;
    }
    Json(ConfiguredSources {
        config_version: active.version,
        sources,
        next_priority_rank,
    })
    .into_response()
}

// ─── Nickname/synonym lexicon editing (finishing the M6 partial) ────────────
//
// The lexicon is a per-org matching input NOT in `er-config::Config` and NOT a
// committed fixture, so editing it at runtime is determinism-safe: it persists
// to the org's own `ER_LEXICON_PATH` CSV (the file the dispatcher seeds from),
// never the packaged fixtures/goldens or any DDL. An edit takes effect on the
// next run, so a PUT enqueues a `run_all_full` (skip_ingest) rebuild — the same
// apply path config-publish uses.

/// The packaged default lexicon returned when an org has none yet (mirrors
/// er-cli's `tests/fixtures/nickname_variants.csv`).
const DEFAULT_LEXICON: [(&str, &str); 12] = [
    ("anthony", "tony"),
    ("beth", "elizabeth"),
    ("bob", "robert"),
    ("bobby", "robert"),
    ("catherine", "cathy"),
    ("chris", "christopher"),
    ("dave", "david"),
    ("elizabeth", "liz"),
    ("james", "jim"),
    ("james", "jimmy"),
    ("michael", "mike"),
    ("sue", "susan"),
];

/// One nickname equivalence: either variant standardizes to the other. The
/// same shape in both directions (`PUT` body and responses).
#[derive(Debug, PartialEq, serde::Deserialize, Serialize, utoipa::ToSchema)]
struct LexiconPair {
    variant_a: String,
    variant_b: String,
}

#[derive(serde::Deserialize)]
struct LexiconPut {
    pairs: Vec<LexiconPair>,
}

/// Read a lexicon CSV (`variant_a,variant_b` with a header row) into pairs, as
/// `load_lexicon`/the dispatcher do. Missing file → empty.
fn read_lexicon_pairs(path: &str) -> Vec<(String, String)> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            l.split_once(',')
                .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
        })
        .collect()
}

/// `GET …/lexicon`: the dataset's nickname pairs.
#[derive(Serialize, utoipa::ToSchema)]
struct Lexicon {
    pairs: Vec<LexiconPair>,
}

/// `PUT …/lexicon`: the saved pairs and the full rebuild they queued.
#[derive(Serialize, utoipa::ToSchema)]
struct LexiconSaved {
    pairs: Vec<LexiconPair>,
    /// The `run_all_full` job that re-standardizes with the new pairs.
    apply_job: String,
}

fn lexicon_pairs(pairs: &[(String, String)]) -> Vec<LexiconPair> {
    pairs
        .iter()
        .map(|(a, b)| LexiconPair {
            variant_a: a.clone(),
            variant_b: b.clone(),
        })
        .collect()
}

/// A sibling file next to `path` (same directory), used to derive an
/// `ER_LEXICON_PATH` from the org's `ER_CONFIG_PATH` when none is set yet.
fn sibling_path(path: &str, name: &str) -> String {
    std::path::Path::new(path).parent().map_or_else(
        || name.to_string(),
        |d| d.join(name).to_string_lossy().into_owned(),
    )
}

/// Viewer+: the org's nickname lexicon (`GET /v1/orgs/{org}/datasets/{ds}/lexicon`). Returns
/// the packaged default when the org has none yet, so the editor never starts empty.
async fn get_lexicon(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match pg::get_org(&client, &org).await {
        Ok(Some(o)) => o,
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let pairs: Vec<(String, String)> = match d.env.get("ER_LEXICON_PATH").and_then(Value::as_str) {
        Some(p) if std::path::Path::new(p).exists() => read_lexicon_pairs(p),
        _ => DEFAULT_LEXICON
            .iter()
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect(),
    };
    Json(Lexicon {
        pairs: lexicon_pairs(&pairs),
    })
    .into_response()
}

/// Steward+: replace the org's nickname lexicon (`PUT /v1/orgs/{org}/datasets/{ds}/lexicon`).
/// Canonicalises + validates each pair, atomically writes the org's
/// `ER_LEXICON_PATH` CSV (deriving + persisting one from `ER_CONFIG_PATH` if
/// unset), then enqueues a `run_all_full` rebuild to apply it.
async fn put_lexicon(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<LexiconPut>,
) -> impl IntoResponse {
    match save_lexicon(principal, state, org, ds, body, None).await {
        Ok(saved) => Json::<LexiconSaved>(saved).into_response(),
        Err(response) => *response,
    }
}

async fn save_lexicon(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    body: LexiconPut,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> Result<LexiconSaved, Box<axum::response::Response>> {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return Err(Box::new(e.into_response()));
    }
    // Validate + canonicalise. Commas/control chars would corrupt the CSV or the
    // lexicon_hash separators, so reject them before canonicalising.
    let mut set: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
    for p in &body.pairs {
        for v in [&p.variant_a, &p.variant_b] {
            if v.contains(',') || v.chars().any(char::is_control) {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "variant names must not contain commas or control characters",
                )));
            }
        }
        match er_std::lexicon::canonical_pair(&p.variant_a, &p.variant_b) {
            Ok(pair) => {
                set.insert(pair);
            }
            Err(e) => {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    e.to_string(),
                )));
            }
        }
    }

    let apply_job = match dictionary_edit::apply(
        &state,
        &principal,
        (&org, &ds),
        dictionary_edit::LEXICON,
        &set,
        audit,
    )
    .await
    {
        Ok(job) => job,
        Err(failure) => return Err(Box::new(dictionary_failure(failure))),
    };
    let pairs: Vec<(String, String)> = set.into_iter().collect();
    Ok(LexiconSaved {
        pairs: lexicon_pairs(&pairs),
        apply_job,
    })
}

// ─── Ignore-words dictionary editing ────────────────────────────────────────
//
// The spec's second dictionary type (stop words), the synonym lexicon's
// sibling and sharing its whole path: a per-org CSV at `ER_IGNORE_WORDS_PATH`
// (derived from `ER_CONFIG_PATH` when unset), Viewer+ read, Steward+ write,
// canonicalise + validate on write, and a `run_all_full` (skip_ingest) rebuild
// enqueued so the edit takes effect. The `ignore_words` transform reads the
// seeded rows at standardize time.

/// The packaged default returned when an org has no ignore-words file yet —
/// the legal-suffix set `company_name_norm` has always stripped hard-coded,
/// as the editor's starting point (the DEFAULT_LEXICON contract).
const DEFAULT_IGNORE_WORDS: &[(&str, &str)] = &[
    ("co", "legal_suffixes"),
    ("company", "legal_suffixes"),
    ("corp", "legal_suffixes"),
    ("corporation", "legal_suffixes"),
    ("gmbh", "legal_suffixes"),
    ("inc", "legal_suffixes"),
    ("incorporated", "legal_suffixes"),
    ("limited", "legal_suffixes"),
    ("llc", "legal_suffixes"),
    ("llp", "legal_suffixes"),
    ("lp", "legal_suffixes"),
    ("ltd", "legal_suffixes"),
    ("plc", "legal_suffixes"),
];

#[derive(serde::Deserialize)]
struct IgnoreWordRow {
    word: String,
    dictionary: String,
}

#[derive(serde::Deserialize)]
struct IgnoreWordsPut {
    rows: Vec<IgnoreWordRow>,
}

/// Read an ignore-words CSV (`word,dictionary` with a header row) into rows.
/// Missing file → empty.
fn read_ignore_words_rows(path: &str) -> Vec<(String, String)> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            l.split_once(',')
                .map(|(w, d)| (w.trim().to_string(), d.trim().to_string()))
        })
        .collect()
}

fn ignore_words_rows_json(rows: &[(String, String)]) -> Vec<Value> {
    rows.iter()
        .map(|(w, d)| json!({ "word": w, "dictionary": d }))
        .collect()
}

/// Viewer+: the org's ignore-words dictionary
/// (`GET /v1/orgs/{org}/datasets/{ds}/ignore-words`). Returns the packaged
/// default when the org has none yet, so the editor never starts empty.
async fn get_ignore_words(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match pg::get_org(&client, &org).await {
        Ok(Some(o)) => o,
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let rows: Vec<(String, String)> =
        match d.env.get("ER_IGNORE_WORDS_PATH").and_then(Value::as_str) {
            Some(p) if std::path::Path::new(p).exists() => read_ignore_words_rows(p),
            _ => DEFAULT_IGNORE_WORDS
                .iter()
                .map(|(w, d)| ((*w).to_string(), (*d).to_string()))
                .collect(),
        };
    Json(json!({ "rows": ignore_words_rows_json(&rows) })).into_response()
}

/// Steward+: replace the org's ignore-words dictionary
/// (`PUT /v1/orgs/{org}/datasets/{ds}/ignore-words`). Canonicalises +
/// validates each row, atomically writes the org's `ER_IGNORE_WORDS_PATH` CSV
/// (deriving + persisting one from `ER_CONFIG_PATH` if unset), then enqueues a
/// `run_all_full` rebuild to apply it — the lexicon's apply path.
async fn put_ignore_words(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<IgnoreWordsPut>,
) -> impl IntoResponse {
    match save_ignore_words(principal, state, org, ds, body, None).await {
        Ok((rows, apply_job)) => {
            Json(json!({ "rows": rows, "apply_job": apply_job })).into_response()
        }
        Err(response) => *response,
    }
}

async fn save_ignore_words(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    body: IgnoreWordsPut,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> Result<(Vec<Value>, String), Box<axum::response::Response>> {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return Err(Box::new(e.into_response()));
    }
    // Validate + canonicalise. Commas/control chars would corrupt the CSV or
    // the hash separators, and a whitespace-bearing word can never match a
    // whitespace-split token — it is a mistake, said so at write time.
    let mut set: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
    for r in &body.rows {
        for v in [&r.word, &r.dictionary] {
            if v.contains(',') || v.chars().any(char::is_control) {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "words and dictionary names must not contain commas or control characters",
                )));
            }
        }
        if r.word.split_whitespace().count() != 1 {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "{:?} is not a single token; ignore words match whitespace-split tokens",
                    r.word
                ),
            )));
        }
        match er_std::ignore_words::canonical_row(&r.word, &r.dictionary) {
            Ok(row) => {
                set.insert(row);
            }
            Err(e) => {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    e.to_string(),
                )));
            }
        }
    }

    let apply_job = match dictionary_edit::apply(
        &state,
        &principal,
        (&org, &ds),
        dictionary_edit::IGNORE_WORDS,
        &set,
        audit,
    )
    .await
    {
        Ok(job) => job,
        Err(failure) => return Err(Box::new(dictionary_failure(failure))),
    };
    let rows: Vec<(String, String)> = set.into_iter().collect();
    Ok((ignore_words_rows_json(&rows), apply_job))
}

fn dictionary_failure(failure: dictionary_edit::Failure) -> axum::response::Response {
    use dictionary_edit::Failure;

    match failure {
        Failure::Unavailable => config_registry_unavailable(),
        Failure::Connect(response) => *response,
        Failure::Database(error) => pg_err(error),
        Failure::Missing(detail) => detail_err(StatusCode::NOT_FOUND, detail),
        Failure::Conflict(detail) => detail_err(StatusCode::CONFLICT, detail),
        Failure::Environment(error) => env_write_err(error),
        Failure::File(detail) => detail_err(StatusCode::INTERNAL_SERVER_ERROR, detail),
    }
}

/// Change tiers (`configsvc.py` `classify_tier`), biggest-blast-radius first.
// `comparison_groups` sits with `comparisons`: it changes what a pair scores.
const TIER_C_BLOCKS: [&str; 6] = [
    "comparisons",
    "comparison_groups",
    "standardization",
    "transforms",
    "replacement_dictionaries",
    "sources",
];
// `constraints` sits with `blocking` because it changes the same thing: which
// pairs are candidates. Editing it needs a re-score, not a retrain.
//
// `models` joins them for the same reason, one level up: changing WHICH models
// score changes every pair's verdict set, and the members are already trained —
// so a re-score, not a retrain. (A member added to the list has never scored
// this corpus at all, which is exactly what tier B's full re-score fixes.)
const TIER_B_BLOCKS: [&str; 3] = ["blocking", "constraints", "models"];
const TIER_A_BLOCKS: [&str; 3] = ["thresholds", "survivorship", SOURCE_PRIORITY_BLOCK];

/// The changed-block name for a `sources` edit confined to `priority_rank`
/// (#1616): reordering which source is trusted most.
///
/// Its own name, and tier A, because `priority_rank` is read by survivorship
/// (`source_priority`) and by master election and by nothing that matches —
/// not ingest's `content_hash`, not standardization, not the model. Reported
/// as `sources` it was tier C, a retrain and a full rebuild, for an edit whose
/// whole effect is which member's value a golden record keeps. Any other
/// change to `sources` still reports `sources` and stays tier C.
const SOURCE_PRIORITY_BLOCK: &str = "sources.priority_rank";
/// Blocks only an operator may change (`configsvc.py`): everything structural.
const OPERATOR_ONLY_BLOCKS: [&str; 7] = [
    "tenant",
    "storage",
    "versions",
    "training",
    "clustering",
    "coherence",
    "generator",
];

/// Top-level config blocks that differ between two configs, compared via their
/// canonical serde representation (the object keys are exactly the 14 S6 blocks).
fn config_changed_blocks(old: &Config, new: &Config) -> Vec<String> {
    let old_v = serde_json::to_value(old).unwrap_or(Value::Null);
    let new_v = serde_json::to_value(new).unwrap_or(Value::Null);
    let old_m = old_v.as_object();
    let new_m = new_v.as_object();
    let mut keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    if let Some(m) = old_m {
        keys.extend(m.keys().cloned());
    }
    if let Some(m) = new_m {
        keys.extend(m.keys().cloned());
    }
    keys.into_iter()
        .filter(|k| old_m.and_then(|m| m.get(k)) != new_m.and_then(|m| m.get(k)))
        .map(|k| {
            if k == "sources" && only_source_priority_changed(old, new) {
                SOURCE_PRIORITY_BLOCK.to_string()
            } else {
                k
            }
        })
        .collect()
}

/// Whether two configs' sources differ only in their `priority_rank`s.
fn only_source_priority_changed(old: &Config, new: &Config) -> bool {
    let unranked = |c: &Config| {
        let mut sources = c.sources.clone();
        for spec in sources.values_mut() {
            spec.priority_rank = 0;
        }
        sources
    };
    unranked(old) == unranked(new)
}

/// The publish tier for a changed-block set: C > B > A, else `None`.
fn tier_for(changed: &[String]) -> Option<&'static str> {
    let hits = |set: &[&str]| changed.iter().any(|b| set.contains(&b.as_str()));
    if hits(&TIER_C_BLOCKS) {
        Some("C")
    } else if hits(&TIER_B_BLOCKS) {
        Some("B")
    } else if hits(&TIER_A_BLOCKS) {
        Some("A")
    } else {
        None
    }
}

/// Atomically write the published YAML to the org's `config_path` (tempfile +
/// rename), the file the dispatcher reads. Synchronous IO is acceptable here —
/// publish is rare and not on a hot path.
fn write_config_file(path: &str, yaml: &str) -> std::io::Result<()> {
    write_config_bytes(std::path::Path::new(path), yaml.as_bytes())
}

fn write_config_bytes(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(metadata) = std::fs::metadata(path) {
        temp.as_file().set_permissions(metadata.permissions())?;
    }
    temp.write_all(contents)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    std::fs::File::open(parent)?.sync_all()
}

/// What publishing a config to a dataset would do, decided without doing it:
/// the shared half of publish and of `POST …/config/validate` (#1010), so a
/// dry run cannot pass a document that publish then refuses.
struct ConfigPreflight {
    /// Problems `config_check` finds in the document itself.
    reference_problems: Vec<String>,
    /// An ensemble member with no ACTIVE registry version.
    model_problem: Option<String>,
    /// The rebuild tier versus the dataset's active config (`C` on a first
    /// publish), `None` when nothing that matters changed.
    tier: Option<&'static str>,
    changed: Vec<String>,
    /// Changed blocks only the operator may publish, empty for the operator.
    operator_only: Vec<String>,
    is_default: bool,
}

async fn config_preflight(
    client: &tokio_postgres::Client,
    d: &pg::DatasetDetail,
    new_config: &Config,
    role: Role,
) -> Result<ConfigPreflight, tokio_postgres::Error> {
    // Publish-time analysis: the config's blocking/comparison definitions must
    // only reference columns the standardized-records table has for this entity
    // type, and its source mappings must name canonical attributes. A mistyped
    // or non-existent column is refused here rather than failing the tenant's
    // first run.
    let mut reference_problems = config_check::config_reference_problems(new_config);
    // The dataset's entity type is fixed at creation; a document declaring the
    // other one would standardize into relations no read of this dataset uses.
    let declared = match new_config.entity_type {
        er_config::EntityType::Person => "person",
        er_config::EntityType::Account => "account",
    };
    if declared != d.entity_type {
        reference_problems.push(format!(
            "the config declares entity_type `{declared}` but dataset '{}' is `{}`; a \
             dataset's entity type is fixed when it is created",
            d.name, d.entity_type
        ));
    }

    // The ensemble's members must exist as ACTIVE registry versions. Refused
    // here, as a 422 naming the member, rather than at run time: a publish is a
    // deliberate act with a human waiting on the response, while the same
    // mistake discovered in the dispatcher is a failed job with the tenant's
    // next rebuild already queued behind it.
    let mut model_problem = None;
    if !new_config.models.is_empty() {
        let active = pg::active_models(client, &d.id).await?;
        let have: std::collections::BTreeSet<&str> =
            active.iter().map(|m| m.name.as_str()).collect();
        let missing: Vec<&str> = new_config
            .models
            .iter()
            .map(|s| s.name.as_str())
            .filter(|n| !have.contains(n))
            .collect();
        if !missing.is_empty() {
            let mut known: Vec<&str> = have.into_iter().collect();
            known.sort_unstable();
            model_problem = Some(format!(
                "`models:` names {} with no ACTIVE version in the registry (active: {})",
                missing.join(", "),
                if known.is_empty() {
                    "none".to_string()
                } else {
                    known.join(", ")
                }
            ));
        }
    }

    // The DATASET's publish context, not the org's. Read from the org row
    // until #1010, which meant a publish to any non-default dataset overwrote
    // the default dataset's config file, classified its tier against the wrong
    // document, and repointed the org — the second dataset's own runs never
    // saw the edit.
    let is_default =
        pg::default_dataset_id(client, &d.org_id).await?.as_deref() == Some(d.id.as_str());

    // Classify the change versus the current active config (first publish => C).
    let (tier, changed): (Option<&'static str>, Vec<String>) = match d.active_config_version {
        None => (Some("C"), Vec::new()),
        Some(av) => {
            let old_yaml = pg::get_config_version(client, &d.id, av)
                .await?
                .map(|v| v.yaml)
                .unwrap_or_default();
            match load_config_str(&old_yaml) {
                Ok(old_config) => {
                    let changed = config_changed_blocks(&old_config, new_config);
                    (tier_for(&changed), changed)
                }
                // A previously-published config that no longer parses: treat the
                // whole document as changed (fail safe to the broadest tier).
                Err(_) => (Some("C"), Vec::new()),
            }
        }
    };

    // Structural (operator-only) blocks may only be changed by the operator.
    let operator_only = if role == Role::Operator {
        Vec::new()
    } else {
        changed
            .iter()
            .filter(|b| OPERATOR_ONLY_BLOCKS.contains(&b.as_str()))
            .cloned()
            .collect()
    };
    Ok(ConfigPreflight {
        reference_problems,
        model_problem,
        tier,
        changed,
        operator_only,
        is_default,
    })
}

/// `POST …/transforms/preview`'s body: a draft config and the one source
/// attribute whose cleanse rules to preview (#1615).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct TransformPreviewIn {
    /// The draft config document. Its `transforms` and
    /// `replacement_dictionaries` are what the preview applies.
    yaml: String,
    /// The config source whose live records are sampled.
    source: String,
    /// The canonical attribute whose rules are previewed (`email`, `phone`, …).
    attribute: String,
    /// How many distinct raw values to return, most frequent first: default
    /// 20, at most 100.
    #[serde(default)]
    sample: Option<i64>,
}

/// One standardized column of a previewed value.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct TransformPreviewColumn {
    /// The standardized column (`phone_e164`, `addr_street`, …).
    column: String,
    /// Its value as the standardize stage computes it from the final value.
    value: Option<String>,
}

/// One distinct raw value and what the draft's rules make of it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct TransformPreviewValue {
    /// The value as delivered; null when absent or NULL.
    raw: Option<String>,
    /// Live records of the source carrying this raw value.
    records: i64,
    /// One of those records' source id: the row the standardized columns
    /// were computed from.
    example_record_id: String,
    /// Each rule's output, in rule order.
    steps: Vec<Option<String>>,
    /// What standardization reads — the last rule's output, or the raw value
    /// when the attribute has no rules.
    final_value: Option<String>,
    /// The attribute's standardized columns.
    standardized: Vec<TransformPreviewColumn>,
}

/// `POST …/transforms/preview`: a draft's cleanse rules over real raw values,
/// rule by rule (#1615).
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct TransformPreview {
    /// The lake snapshot sampled.
    snapshot: i64,
    source: String,
    attribute: String,
    /// The delivered column the attribute is mapped from.
    column: String,
    /// The draft's rules for the attribute, in order, as configured.
    rules: Vec<Value>,
    /// Live records of the source considered.
    records: i64,
    /// Distinct raw values among them; `values` holds at most the sample.
    distinct_values: i64,
    values: Vec<TransformPreviewValue>,
}

/// Steward+: preview a draft's cleanse rules against a source's real raw
/// values (`POST /v1/orgs/{org}/datasets/{ds}/transforms/preview`, #1615).
///
/// Samples the source's live records' distinct values of the attribute's
/// column, most frequent first, and answers each with every rule's output,
/// the final value and the standardized column(s) the stage makes of it — the
/// stage's own SQL over the sampled rows, so the preview is what a run would
/// standardize. Stores nothing and queues nothing.
///
/// Steward rather than viewer because the answer is raw delivered values, which
/// is exactly what the profile gates to steward+.
async fn transform_preview(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<TransformPreviewIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let draft = match load_config_str(&body.yaml) {
        Ok(c) => c,
        Err(e) => return config_invalid(&e).into_response(),
    };
    if draft.entity_type.is_person() == (d.entity_type == "account") {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "the draft's entity_type differs from dataset '{ds}', which is `{}`; a \
                 dataset's entity type is fixed when it is created",
                d.entity_type
            ),
        );
    }
    let column =
        match er_cli::transform_preview::mapped_column(&draft, &body.source, &body.attribute) {
            Ok(c) => c,
            Err(e) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")),
        };
    let rules: Vec<Value> = draft
        .transforms
        .get(&body.attribute)
        .map(|rules| {
            rules
                .iter()
                .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
                .collect()
        })
        .unwrap_or_default();
    let sample = usize::try_from(body.sample.unwrap_or(20)).unwrap_or(1);
    let (source, attribute) = (body.source, body.attribute);
    let (src, attr) = (source.clone(), attribute.clone());
    let result = with_dataset_lake(d, move |session, dataset| {
        let path = |key: &str| {
            dataset
                .env
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let lexicon = path("ER_LEXICON_PATH")
            .filter(|p| std::path::Path::new(p).exists())
            .map_or_else(
                || {
                    DEFAULT_LEXICON
                        .iter()
                        .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
                        .collect()
                },
                |p| read_lexicon_pairs(&p),
            );
        let ignore_words = path("ER_IGNORE_WORDS_PATH")
            .map(|p| read_ignore_words_rows(&p))
            .unwrap_or_default();
        let snapshot = session.latest_snapshot_version()?;
        er_cli::transform_preview::preview_transforms(
            session,
            snapshot,
            &draft,
            &er_cli::transform_preview::PreviewRequest {
                source: &src,
                attribute: &attr,
                sample,
                lexicon: &lexicon,
                ignore_words: &ignore_words,
            },
        )
    })
    .await;
    let preview = match result {
        Ok(Ok(p)) => p,
        // The lake answered and the draft's own SQL did not run — an invalid
        // regular expression, a substring past the type's range: the draft's
        // to fix, so a 422 that says which.
        Ok(Err(e)) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("the draft's rules for `{attribute}` could not be previewed: {e:#}"),
            );
        }
        Err(r) => return *r,
    };
    Json(TransformPreview {
        snapshot: preview.snapshot,
        source,
        attribute,
        column,
        rules,
        records: preview.records,
        distinct_values: preview.distinct_values,
        values: preview
            .values
            .into_iter()
            .map(|v| TransformPreviewValue {
                raw: v.raw,
                records: v.records,
                example_record_id: v.example_record_id,
                steps: v.steps,
                final_value: v.final_value,
                standardized: v
                    .standardized
                    .into_iter()
                    .map(|(column, value)| TransformPreviewColumn { column, value })
                    .collect(),
            })
            .collect(),
    })
    .into_response()
}

/// `POST …/config/validate`: what publishing this document would do, decided
/// without storing or publishing anything.
#[derive(Serialize, utoipa::ToSchema)]
struct ConfigValidation {
    /// True when publish would accept the document as written.
    valid: bool,
    /// Every reason publish would refuse it, each naming what to change.
    problems: Vec<String>,
    /// The canonical document's hash, the value a run records as the config
    /// it executed under; null when the YAML does not load.
    config_hash: Option<String>,
    /// The rebuild tier publish would queue (`A`, `B` or `C`), versus the
    /// dataset's active config; null when nothing that matters changed.
    tier: Option<String>,
    /// The top-level blocks that differ from the active config.
    changed_blocks: Vec<String>,
    /// Each source checked against the dataset's grain — its record key, its
    /// mapping and how many rows its latest delivery carries per entity
    /// (#1612). A `blocking` finding is also listed in `problems` and makes the
    /// document invalid; the rest are advisory.
    findings: Vec<SourceFinding>,
}

/// One source checked against its dataset's grain (`config/validate`, #1612).
///
/// The codes are the profile-findings registry's (P013–P017), the same ones a
/// raw profile of the source stores, so a finding seen at validation and the
/// one on the source's profile are the same rule saying the same thing.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct SourceFinding {
    /// The config source it is about.
    source: String,
    /// The registry code, e.g. `P013`.
    code: String,
    /// `error`, `warning` or `info`.
    severity: String,
    /// True when the finding makes the document invalid: publish refuses it.
    blocking: bool,
    /// The delivered column, or the attribute, it is about.
    column_name: String,
    /// One sentence carrying its numbers and its remedy.
    message: String,
    /// The measurements behind the message: counts and column names, never
    /// a delivered value.
    detail: Value,
}

/// Check every source of a candidate config against the dataset's grain.
///
/// Two inputs, because neither alone can see everything: the document TEXT,
/// for a mapping that names an attribute twice (the parsed config has already
/// kept only the last column), and each source's latest delivery in the
/// dataset's lake, for its record key and its rows per entity.
///
/// The lake half is best-effort and fails OPEN: a dataset with no deliveries
/// yet, or a lake that cannot be opened right now, is measured as "not
/// delivered" and the delivery rules stay silent. A gate that refused every
/// publish while the lake was unreachable would block the tenant for an outage
/// that is not theirs. Logged, so a silent result and a failed read remain
/// distinguishable.
async fn config_grain_findings(
    d: &pg::DatasetDetail,
    config: &Config,
    yaml: &str,
) -> Vec<SourceFinding> {
    let repeated = er_config::repeated_source_attributes(yaml);
    let grain = er_cli::grain::grain_of(config.entity_type);
    let sources: Vec<(String, er_config::SourceSpec)> = config
        .sources
        .iter()
        .map(|(name, spec)| (name.clone(), spec.clone()))
        .collect();
    let measure = sources.clone();
    let dataset = d.name.clone();
    let deliveries = with_dataset_lake(d.clone(), move |session, _| {
        let Ok(snapshot) = session.latest_snapshot_version() else {
            return std::collections::BTreeMap::new();
        };
        let mut out = std::collections::BTreeMap::new();
        for (name, spec) in &measure {
            match er_cli::grain::measure_delivery(session, snapshot, name, spec, grain) {
                Ok(Some(delivery)) => {
                    out.insert(name.clone(), delivery);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(
                    er.dataset = %dataset, source = %name, error = %format!("{e:#}"),
                    "measuring a source against its grain failed"
                ),
            }
        }
        out
    })
    .await
    .unwrap_or_default();
    let mut findings = Vec::new();
    for (name, spec) in &sources {
        let repeated = repeated.get(name).map_or(&[][..], Vec::as_slice);
        for f in er_cli::grain::source_findings(grain, name, spec, repeated, deliveries.get(name)) {
            findings.push(SourceFinding {
                source: name.clone(),
                code: f.code.0.to_string(),
                severity: f.severity.as_str().to_string(),
                blocking: f.blocks,
                column_name: f.column_name,
                message: f.message,
                detail: f.detail,
            });
        }
    }
    findings
}

/// A blocking grain finding as a `problems` entry: the source, the sentence
/// and the code to look up.
fn grain_problem(f: &SourceFinding) -> String {
    format!("source `{}`: {} ({})", f.source, f.message, f.code)
}

/// Admin+: validate a candidate config against a dataset without storing it
/// (`POST /v1/orgs/{org}/datasets/{ds}/config/validate`). Runs every check
/// publish runs — the document's structure, its source mappings, its blocking
/// and comparison columns, the dataset's entity type, the ensemble's registry
/// versions and the operator-only blocks — and reports all of them at once, so
/// a customer can fix a draft before any version exists or any run is queued.
async fn validate_config(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<ConfigIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let config = match load_config_str(&body.yaml) {
        Ok(c) => c,
        Err(e) => {
            return Json(ConfigValidation {
                valid: false,
                problems: vec![format!("config error: {e}")],
                config_hash: None,
                tier: None,
                changed_blocks: Vec::new(),
                findings: Vec::new(),
            })
            .into_response();
        }
    };
    let preflight = match config_preflight(&client, &d, &config, principal.role).await {
        Ok(p) => p,
        Err(e) => return pg_err(e),
    };
    let mut problems = preflight.reference_problems;
    problems.extend(preflight.model_problem);
    if !preflight.operator_only.is_empty() {
        problems.push(format!(
            "blocks {:?} are operator-only; an admin key cannot publish a change to them",
            preflight.operator_only
        ));
    }
    // The grain checks publish runs too, so a dry run cannot pass what publish
    // then refuses.
    let findings = config_grain_findings(&d, &config, &body.yaml).await;
    problems.extend(findings.iter().filter(|f| f.blocking).map(grain_problem));
    Json(ConfigValidation {
        valid: problems.is_empty(),
        problems,
        config_hash: Some(config_hash(&config)),
        tier: preflight.tier.map(str::to_string),
        changed_blocks: preflight.changed,
        findings,
    })
    .into_response()
}

/// `POST …/survivorship/preview`'s body: a draft config and which entities to
/// assemble under it (#1616).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SurvivorshipPreviewIn {
    /// The draft config document. Its `survivorship` chains,
    /// `survivorship_groups` and each source's `priority_rank` are what the
    /// preview applies; the other blocks are read but not checked here
    /// (`config/validate` checks them).
    yaml: String,
    /// How many multi-record entities to sample when `entity_ids` is empty:
    /// default 10, at most 50.
    #[serde(default)]
    sample: Option<i64>,
    /// Preview exactly these entities instead of a sample (at most 50).
    #[serde(default)]
    entity_ids: Vec<String>,
}

/// One golden field of one previewed entity, under the active config and the
/// draft.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct SurvivorshipPreviewField {
    /// The golden-record column.
    column: String,
    /// The survivorship token that decides it under the draft (`address`
    /// decides every address column at once).
    attribute: String,
    /// The golden value under the active config.
    current_value: Option<String>,
    /// The golden value under the draft.
    proposed_value: Option<String>,
    /// The source system of the member record that supplied the active value.
    current_source: Option<String>,
    /// The source system of the member record that would supply the draft's.
    proposed_source: Option<String>,
    /// The rule that decided the active value (`tiebreak_deterministic` when
    /// every rule tied).
    current_rule: Option<String>,
    /// The rule that would decide the draft's.
    proposed_rule: Option<String>,
    /// Whether the golden value changes.
    changed: bool,
}

/// One previewed entity.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct SurvivorshipPreviewEntity {
    /// The resolved entity.
    entity_id: String,
    /// The member records the rules chose among.
    members: i64,
    /// Whether any of its golden values changes.
    changed: bool,
    fields: Vec<SurvivorshipPreviewField>,
}

/// `POST …/survivorship/preview`: what a draft's golden-record rules would do
/// to real golden records (#1616).
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct SurvivorshipPreview {
    /// The lake snapshot both assemblies read.
    snapshot: i64,
    /// Entities assembled.
    sampled: i64,
    /// Of those, the entities whose golden record changes.
    changed_entities: i64,
    /// Golden fields that change across the sample.
    changed_fields: i64,
    entities: Vec<SurvivorshipPreviewEntity>,
}

impl From<&er_cli::survivorship_preview::SurvivorshipPreview> for SurvivorshipPreview {
    fn from(p: &er_cli::survivorship_preview::SurvivorshipPreview) -> Self {
        let entities: Vec<SurvivorshipPreviewEntity> = p
            .entities
            .iter()
            .map(|e| SurvivorshipPreviewEntity {
                entity_id: e.entity_id.clone(),
                members: e.members,
                changed: e.changed(),
                fields: e
                    .fields
                    .iter()
                    .map(|f| SurvivorshipPreviewField {
                        column: f.column.clone(),
                        attribute: f.attribute.clone(),
                        current_value: f.current_value.clone(),
                        proposed_value: f.proposed_value.clone(),
                        current_source: f.current_source.clone(),
                        proposed_source: f.proposed_source.clone(),
                        current_rule: f.current_rule.clone(),
                        proposed_rule: f.proposed_rule.clone(),
                        changed: f.changed(),
                    })
                    .collect(),
            })
            .collect();
        let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        Self {
            snapshot: p.snapshot,
            sampled: count(entities.len()),
            changed_entities: count(entities.iter().filter(|e| e.changed).count()),
            changed_fields: count(
                entities
                    .iter()
                    .flat_map(|e| e.fields.iter())
                    .filter(|f| f.changed)
                    .count(),
            ),
            entities,
        }
    }
}

/// Steward+: preview a draft's golden-record rules against real golden
/// records (`POST /v1/orgs/{org}/datasets/{ds}/survivorship/preview`, #1616).
///
/// Runs the golden stage's own survivorship and assembly twice — under the
/// active config and under the draft — over a sample of the dataset's
/// multi-record entities (or the `entity_ids` named), from one lake snapshot,
/// and answers each golden field both ways with the source and the rule that
/// won it. Stores nothing and queues nothing.
///
/// Steward rather than viewer for the reason the profile's value-bearing
/// fields are steward+: the answer is golden values for entities the caller
/// did not name, which a viewer has no other way to enumerate. Steward
/// override pins are applied after survivorship in a run and are not part of
/// this answer.
async fn survivorship_preview(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SurvivorshipPreviewIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let draft = match load_config_str(&body.yaml) {
        Ok(c) => c,
        Err(e) => return config_invalid(&e).into_response(),
    };
    let account = d.entity_type == "account";
    if draft.entity_type.is_person() == account {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "the draft's entity_type differs from dataset '{ds}', which is `{}`; a \
                 dataset's entity type is fixed when it is created",
                d.entity_type
            ),
        );
    }
    // A chain the golden stage would refuse is the draft's mistake: say so
    // before the lake is opened, as a 422 naming the rule.
    if let Err(e) = er_cli::survivorship_preview::assembly_sql(&draft, account, "") {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}"));
    }
    // The active config is the "current" side. With none published yet there
    // are no golden records to compare against, so the draft stands for both.
    let current = match d.active_config_version {
        Some(version) => match pg::get_config_version(&client, &d.id, version).await {
            Ok(Some(row)) => load_config_str(&row.yaml).unwrap_or_else(|_| draft.clone()),
            Ok(None) => draft.clone(),
            Err(e) => return pg_err(e),
        },
        None => draft.clone(),
    };
    let sample = usize::try_from(body.sample.unwrap_or(10)).unwrap_or(1);
    let ids = body.entity_ids;
    let result = with_dataset_lake(d, move |session, _| {
        let snapshot = session.latest_snapshot_version()?;
        er_cli::survivorship_preview::preview_survivorship(
            session, snapshot, &current, &draft, &ids, sample,
        )
    })
    .await;
    match result {
        Ok(Ok(preview)) => Json(SurvivorshipPreview::from(&preview)).into_response(),
        Ok(Err(e)) => detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("survivorship preview: {e:#}"),
        ),
        Err(r) => *r,
    }
}

/// Review the actual version under the dataset lock. Ordinary publication and
/// source activation must classify a change against the same predecessor.
async fn review_publication(
    tx: &tokio_postgres::Transaction<'_>,
    org: &pg::OrgDetail,
    dataset: &pg::DatasetDetail,
    version: i64,
    role: Role,
) -> Result<publication::Reviewed, Box<axum::response::Response>> {
    let client = tx.client();
    let db = |error| Box::new(pg_err(error));
    let detail = pg::get_config_version(client, &dataset.id, version)
        .await
        .map_err(db)?
        .ok_or_else(|| {
            Box::new(config_version_missing(&org.name, &version.to_string()).into_response())
        })?;
    let config = load_config_str(&detail.yaml)
        .map_err(|error| Box::new(config_invalid(&error).into_response()))?;
    let preflight = config_preflight(client, dataset, &config, role)
        .await
        .map_err(db)?;
    let invalid = |problems: &[String]| {
        Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "the config cannot be published as written: {}",
                problems.join("; ")
            ),
        ))
    };
    if !preflight.reference_problems.is_empty() {
        return Err(invalid(&preflight.reference_problems));
    }
    if let Some(problem) = preflight.model_problem {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            problem,
        )));
    }
    if !preflight.operator_only.is_empty() {
        return Err(Box::new(detail_err(
            StatusCode::FORBIDDEN,
            format!(
                "blocks {:?} are operator-only; publish refused",
                preflight.operator_only
            ),
        )));
    }
    let blocking: Vec<_> = config_grain_findings(dataset, &config, &detail.yaml)
        .await
        .iter()
        .filter(|finding| finding.blocking)
        .map(grain_problem)
        .collect();
    if !blocking.is_empty() {
        return Err(invalid(&blocking));
    }
    if org.state != "active" {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            format!("org '{}' is not active", org.name),
        )));
    }
    if dataset.state != "active" {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            format!(
                "dataset '{}' is {}; only an active dataset publishes",
                dataset.name, dataset.state
            ),
        )));
    }
    // Include the predecessor's publish time, so rolling back and publishing
    // again creates new work even when both version numbers have appeared before.
    let event = match dataset.active_config_version {
        Some(prior) => {
            let stamp = pg::get_config_version(client, &dataset.id, prior)
                .await
                .map_err(db)?
                .and_then(|row| row.published_at)
                .unwrap_or_default();
            format!("{version}:from:{prior}@{stamp}")
        }
        None => format!("{version}:from:none"),
    };
    Ok(publication::Reviewed {
        yaml: detail.yaml,
        config,
        tier: preflight.tier,
        changed: preflight.changed,
        is_default: preflight.is_default,
        event,
    })
}

/// Admin+ (operator for structural blocks): publish a draft config version
/// (`POST /v1/orgs/{org}/datasets/{ds}/config/versions/{version}/publish`; the Python
/// `{version}:publish` action). Re-validates, classifies the change tier versus
/// the current active config, writes the YAML to `config_path`, points
/// `active_config_version` at it, and enqueues the tier's rebuild jobs.
///
/// Soundness note: this refuses to publish to a non-active org up front (409)
/// rather than publishing then 409-ing at enqueue as the Python does — an atomic
/// refusal avoids a half-applied publish.
async fn publish_config_version(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, version)): Path<(String, String, String)>,
) -> impl IntoResponse {
    publish_config_with_audit(principal, state, org, ds, version, None).await
}

async fn publish_config_with_audit(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    version: String,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(version) = parse_version(&version) else {
        return config_version_missing(&org, &version).into_response();
    };
    let Some(dsn) = &state.dsn else {
        return config_registry_unavailable();
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };

    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };

    if let Err(e) = pg::set_actor(&client, &principal.actor).await {
        return pg_err(e);
    }
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(e) => return pg_err(e),
    };
    // Another publication may have committed since the scoped dataset lookup.
    // Re-read under its lock before computing what work the change requires.
    if let Err(e) = er_entities::dataset::read::lock_for_source_draft(&tx, &d.id).await {
        return pg_err(e);
    }
    let d = match dataset_or_404(tx.client(), &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let publication::Reviewed {
        yaml,
        config: new_config,
        tier,
        changed,
        is_default,
        event: publish_event,
    } = match review_publication(&tx, &org_row, &d, version, principal.role).await {
        Ok(review) => review,
        Err(r) => return *r,
    };
    if let Some(audit) = staff_audit
        && let Err(error) = audit.record(&tx).await
    {
        return pg_err(error);
    }
    if let Err(e) = write_config_file(&d.config_path, &yaml) {
        return detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("config write: {e}"),
        );
    }
    let publication = publication::Publication {
        org: &org_row,
        dataset: &d,
        version,
        tier,
        is_default,
        event: &publish_event,
        cadence: &new_config.correction_pass.cadence,
    };
    let jobs_enqueued = match publication.record(&tx, &principal).await {
        Ok(jobs) => jobs.into_ids(),
        Err(e) => return pg_err(e),
    };
    if let Err(e) = tx.commit().await {
        return pg_err(e);
    }

    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "config.publish",
        &json!({ "version": version, "tier": tier }),
    )
    .await;
    // `config.published` (O3c). Queued through the outbox, like every other
    // event: a POST inline here would make a tenant's unreachable endpoint
    // slow down — or fail — their own publish.
    //
    // Best-effort: the version IS published and its rebuild jobs are queued, so
    // failing the response because an event could not be enqueued would report
    // failure for work that succeeded.
    if let Err(e) = webhook::emit(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        &org,
        "config.published",
        &json!({
            "version": version,
            "tier": tier,
            "changed_blocks": changed,
            "jobs_enqueued": jobs_enqueued,
            "published_by": principal.actor,
        }),
    )
    .await
    {
        tracing::warn!(er.org = %org, er.version = version, error = %e, "the config.published webhook was not queued");
    }
    // Computed after everything that can fail has already succeeded, so the
    // ordering itself guarantees an advisory cannot cost a tenant a publish.
    let advisories = publish_advisories(&state, &org, &ds, &new_config).await;
    (
        StatusCode::OK,
        Json(ConfigPublished {
            org,
            version,
            tier: tier.map(str::to_string),
            changed_blocks: changed,
            jobs_enqueued,
            published_by: principal.actor,
            // Computed AFTER the publish committed, so it cannot affect it
            // even by failing.
            advisories,
        }),
    )
        .into_response()
}

/// What the latest standardized profile says about a config's blocking columns.
///
/// Best-effort to the point of being uninterruptible: every failure path
/// returns an empty list. A publish must not depend on the profiler having run,
/// on the lake being openable, or on a read succeeding — the config is already
/// committed by the time this is called, so the only thing an error here could
/// do is turn a successful publish into a failed request.
///
/// Logged rather than silent, because "no advisories" and "the advisory read
/// failed" look identical in the response and only one of them is worth
/// investigating.
async fn publish_advisories(
    state: &AppState,
    org: &str,
    ds: &str,
    config: &er_config::Config,
) -> Vec<String> {
    // The config just published, passed in rather than re-read: advising on a
    // re-fetch would race the write and could describe the previous version.
    let Ok(dataset) = dataset_for_lake(state, org, ds).await else {
        return Vec::new();
    };
    let config = config.clone();
    let org = org.to_owned();
    let ds = ds.to_owned();
    with_dataset_lake(dataset, move |session, _dataset| {
        let Ok(snapshot) = session.latest_snapshot_version() else {
            return Vec::new();
        };
        match read::profiled_standardized_columns(session, snapshot) {
            Ok(columns) => config_check::profile_advisories(&config, &columns),
            Err(e) => {
                tracing::warn!(
                    er.org = %org, er.dataset = %ds, error = %e,
                    "reading the profile for publish advisories failed"
                );
                Vec::new()
            }
        }
    })
    .await
    .unwrap_or_default()
}

#[derive(Deserialize)]
struct EnqueueJob {
    kind: String,
    #[serde(default)]
    priority: i64,
    /// Restrict the run to a `segments` entry of the active config (#54). A
    /// NAME, not a predicate: the SQL lives in the published config, which has
    /// been parsed and column-checked, so a request can never introduce any.
    #[serde(default)]
    segment: Option<String>,
    /// Run options. The top-level `segment` takes precedence when both are set.
    params: Option<RunJobOptions>,
}

#[derive(Deserialize)]
struct RunJobOptions {
    /// Resolve records that are already in the lake without ingesting another delivery.
    #[serde(default)]
    skip_ingest: bool,
    /// A named segment of the published configuration.
    segment: Option<String>,
}

impl EnqueueJob {
    fn segment(&self) -> Option<&str> {
        self.segment
            .as_deref()
            .or_else(|| self.params.as_ref()?.segment.as_deref())
    }

    fn queued_params(&self) -> Value {
        let mut params = serde_json::Map::new();
        if let Some(segment) = self.segment() {
            params.insert("segment".into(), json!(segment));
        }
        if self
            .params
            .as_ref()
            .is_some_and(|params| params.skip_ingest)
        {
            params.insert("skip_ingest".into(), Value::Bool(true));
        }
        Value::Object(params)
    }
}

/// Steward+: enqueue a job for an org (`POST /v1/orgs/{org}/datasets/{ds}/jobs`).
async fn create_job(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    Json(body): Json<EnqueueJob>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let key = match idempotency_key(&headers) {
        Ok(key) => key,
        Err(response) => return *response,
    };
    create_job_with_key(principal, state, org, ds, body, key, None).await
}

async fn create_job_with_key(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    body: EnqueueJob,
    key: Option<String>,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if body.kind.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "kind required" })),
        )
            .into_response();
    }
    if let Some(dsn) = &state.dsn {
        let mut client = match connect_pg(dsn).await {
            Ok(c) => c,
            Err(r) => return *r,
        };
        let org_row = match org_or_404(&client, &org).await {
            Ok(r) => r,
            Err(r) => return *r,
        };
        let d = match dataset_or_404(&client, &org_row, &ds).await {
            Ok(row) => row,
            Err(r) => return *r,
        };
        let params = body.queued_params();
        // Request keys cannot collide with provisioning, publishing, or other
        // internally queued work in the workspace's shared key index.
        let key = key.map(|key| format!("job-submit:{key}"));
        if let Some(key) = &key {
            match er_entities::job::read::by_idempotency_key(&client, &org_row.id, key).await {
                Ok(rows) => {
                    if let Some(job) = rows.into_iter().next() {
                        return replay_job_with_audit(
                            &client,
                            &job,
                            &d.id,
                            &body,
                            &params,
                            staff_audit,
                        )
                        .await;
                    }
                }
                Err(error) => return pg_err(error),
            }
        }
        if let Err(e) = refuse_unless_active_dataset(&org_row, &d, "jobs") {
            return *e;
        }
        // Resolve the segment NAME against the published config here, so an
        // unknown name is a 422 at submit time naming the segments that do
        // exist — rather than a job that sits in the queue and then fails.
        if let Some(name) = body.segment() {
            let config = match dataset_active_config(&client, &d).await {
                Ok(c) => c,
                Err(r) => return *r,
            };
            if !config.segments.contains_key(name) {
                let known: Vec<&str> = config.segments.keys().map(String::as_str).collect();
                return detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!(
                        "segment '{name}' is not in the published config (declared: {})",
                        if known.is_empty() {
                            "none".to_string()
                        } else {
                            known.join(", ")
                        }
                    ),
                )
                .into_response();
            }
        }
        let mut accepted_params = params.clone();
        source_activation::pin_version(
            &mut accepted_params,
            &body.kind,
            d.active_config_version
                .filter(|_| state.write_accepted_config_pins),
        );
        let tx = match client.transaction().await {
            Ok(tx) => tx,
            Err(error) => return pg_err(error),
        };
        return match pg::enqueue_with_outcome(
            &tx,
            &org_row.id,
            Some(d.id.as_str()),
            &body.kind,
            body.priority,
            key.as_deref(),
            Some(&accepted_params),
            principal.provenance(),
        )
        .await
        {
            Ok((job, true)) => {
                if let Err(error) = pg::audit(
                    &tx,
                    &principal.actor,
                    Some(&org),
                    None,
                    "job.submit",
                    &json!({ "job_id": job.id, "kind": body.kind, "segment": body.segment() }),
                )
                .await
                {
                    return pg_err(error);
                }
                if let Some(audit) = staff_audit
                    && let Err(error) = audit.record(&tx).await
                {
                    return pg_err(error);
                }
                if let Err(error) = tx.commit().await {
                    return pg_err(error);
                }
                job_accepted(&job, false)
            }
            Ok((job, false)) => {
                // The upsert's no-op update can still stamp `updated_at`.
                // Roll it back and return the actual stored receipt.
                if let Err(error) = tx.rollback().await {
                    return pg_err(error);
                }
                match pg::get_job(&client, &org_row.id, &job.id).await {
                    Ok(Some(job)) => {
                        replay_job_with_audit(&client, &job, &d.id, &body, &params, staff_audit)
                            .await
                    }
                    Ok(None) => detail_err(StatusCode::NOT_FOUND, "no such job"),
                    Err(error) => pg_err(error),
                }
            }
            Err(e) => pg_err(e),
        };
    }
    let job = enqueue_traced(
        &state,
        &org,
        &body.kind,
        body.priority,
        principal.trace_context.as_deref(),
    );
    job_accepted(&job, false)
}

async fn replay_job_with_audit(
    client: &tokio_postgres::Client,
    job: &Job,
    dataset_id: &str,
    body: &EnqueueJob,
    params: &Value,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    let response = replay_job(job, dataset_id, body, params);
    if response.status().is_success()
        && let Some(audit) = staff_audit
        && let Err(error) = audit.record(client).await
    {
        return pg_err(error);
    }
    response
}

fn replay_job(
    job: &Job,
    dataset_id: &str,
    body: &EnqueueJob,
    params: &Value,
) -> axum::response::Response {
    if job.dataset_id.as_deref() != Some(dataset_id)
        || job.kind != body.kind
        || job.priority != body.priority
        || !source_activation::same_run_options(&job.params, params)
    {
        return detail_err(
            StatusCode::CONFLICT,
            "Idempotency-Key already names a different job",
        );
    }
    job_accepted(job, true)
}

fn job_accepted(job: &Job, replayed: bool) -> axum::response::Response {
    let mut headers = axum::http::HeaderMap::new();
    if replayed {
        headers.insert(
            "Idempotent-Replayed",
            axum::http::HeaderValue::from_static("true"),
        );
    }
    (
        StatusCode::ACCEPTED,
        headers,
        Json(er_entities::job::JobWire::from(job)),
    )
        .into_response()
}

/// Enqueue a `queued` job directly (the body of `create_job`, reusable by the
/// dispatcher and tests). Returns the minted job.
///
/// Untraced: delegates to [`enqueue_traced`] with no trace context, which is
/// what a test or a dispatcher-internal enqueue wants.
pub fn enqueue(state: &AppState, org: &str, kind: &str, priority: i64) -> Job {
    enqueue_traced(state, org, kind, priority, None)
}

/// [`enqueue`], carrying the caller's trace context onto the job so the
/// in-memory store matches the Postgres path. Kept separate rather than widening
/// [`enqueue`] so the existing call sites — all of them tests and the
/// dispatcher, none of which have a request in scope — stay as they are.
pub fn enqueue_traced(
    state: &AppState,
    org: &str,
    kind: &str,
    priority: i64,
    trace_context: Option<&str>,
) -> Job {
    let mut store = state.store.lock().unwrap();
    let job_id = format!("job-{}", store.next);
    store.next += 1;
    let now = chrono::Utc::now();
    let job = Job {
        id: job_id,
        org_id: org.to_string(),
        dataset_id: None,
        kind: kind.to_string(),
        params: serde_json::json!({}),
        state: "queued".to_string(),
        priority,
        idempotency_key: None,
        run_id: None,
        attempt: 0,
        max_attempts: 3,
        error_class: None,
        error_detail: None,
        not_before: None,
        created_by: None,
        schedule_id: None,
        resource_class: None,
        trace_context: trace_context.map(str::to_string),
        structural_fingerprint: None,
        policy_hash: None,
        image_digest: None,
        clear_number: None,
        owner_epoch: None,
        created_at: now,
        updated_at: now,
        started_at: None,
        finished_at: None,
    };
    store.jobs.push(job.clone());
    job
}

/// Dispatch one job (the control-plane -> data-plane bridge, S-queue claim):
/// claim the highest-priority `queued` job (ties broken by enqueue order, like
/// the Postgres `ORDER BY priority DESC, job_id`), mark it `running`, run it via
/// `runner`, then record `succeeded`/`failed`. Returns the job in its final
/// state, or `None` if nothing was queued.
///
/// `runner` is injected so the queue mechanics stay backend-agnostic: the binary
/// wires a runner that opens the job's DuckLake and invokes `er_cli::run_all`;
/// the in-memory store here becomes the Postgres SKIP-LOCKED queue later.
pub fn dispatch_next(
    state: &AppState,
    runner: impl FnOnce(&Job) -> Result<(), String>,
) -> Option<Job> {
    let job = {
        let mut store = state.store.lock().unwrap();
        let idx = store
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| j.state == "queued")
            .max_by(|a, b| {
                a.1.priority.cmp(&b.1.priority).then_with(|| b.0.cmp(&a.0)) // earlier index wins the tie
            })
            .map(|(i, _)| i)?;
        store.jobs[idx].state = "running".to_string();
        store.jobs[idx].clone()
    };

    let outcome = runner(&job);

    let mut store = state.store.lock().unwrap();
    let slot = store
        .jobs
        .iter_mut()
        .find(|j| j.id == job.id)
        .expect("claimed job still present");
    slot.state = if outcome.is_ok() {
        "succeeded"
    } else {
        "failed"
    }
    .to_string();
    Some(slot.clone())
}

/// One dataset's jobs, newest first: the body of `GET …/jobs`.
#[derive(Serialize, utoipa::ToSchema)]
struct JobList {
    jobs: Vec<er_entities::job::JobWire>,
}

/// Every try of every task of one job: the body of `GET …/jobs/{job_id}/tasks`.
#[derive(Serialize, utoipa::ToSchema)]
struct TaskList {
    tasks: Vec<er_entities::task_instance::TaskInstanceWire>,
}

/// A fresh planning job accepted for a resume: the body of `POST …/jobs/{job_id}/resume`.
#[derive(Serialize, utoipa::ToSchema)]
struct ResumeAccepted {
    job_id: String,
    state: &'static str,
}

/// A task clear and what each of its arms did: the body of
/// `POST …/jobs/{job_id}/tasks/{task_id}/clear`. Fields are in the order the
/// `json!` object this replaced emitted them, which serde_json sorts.
#[derive(Serialize, utoipa::ToSchema)]
struct ClearAccepted {
    cleared: Vec<String>,
    demanded_upstream: Vec<String>,
    reopened: bool,
    reset: usize,
    restarting: usize,
    rotated: usize,
}

/// The query parameters of `list_jobs`.
#[derive(Debug, Clone, Default, Deserialize)]
struct ListJobsQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Only items in this state.
    state: Option<String>,
}

/// Viewer+: list an org's jobs, newest first (`GET /v1/orgs/{org}/datasets/{ds}/jobs`).
async fn list_jobs(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<ListJobsQuery>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    match jobs_for_dataset(&state, &org, &ds, params).await {
        Ok(jobs) => Json(JobList { jobs }).into_response(),
        Err(response) => *response,
    }
}

async fn jobs_for_dataset(
    state: &AppState,
    org: &str,
    ds: &str,
    params: ListJobsQuery,
) -> Result<Vec<er_entities::job::JobWire>, Box<axum::response::Response>> {
    // `limit` and `state` were accepted and IGNORED: this handler had no `Query`
    // extractor at all, and `pg::list_jobs` passed `i64::MAX` ("no page cap on
    // the per-org view"). Meanwhile the BFF forwards both (`PASSTHROUGH` in
    // `api/orgs/[org]/jobs/route.ts`), `useJobs` asks for `?limit=20`, and
    // `grow-your-data.spec.ts` asks for `?limit=3` and then asserts exactly
    // three kinds — which cannot hold on a tenant that accumulates jobs.
    //
    // Validated and parsed the same way `jobs_global` does, so the two job views
    // answer the same query the same way.
    if let Some(s) = params.state.as_ref()
        && !JOB_STATES.contains(&s.as_str())
    {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown state '{s}'"),
        )));
    }
    let limit = read::parse_limit(params.limit.as_deref());
    let state_filter = params.state.as_deref();
    if let Some(dsn) = &state.dsn {
        let client = connect_pg(dsn).await?;
        let org_row = org_or_404(&client, org).await?;
        let d = dataset_or_404(&client, &org_row, ds).await?;
        // Filter the dataset before applying the page size. An org-level job
        // belongs to no dataset, and a busy sibling must not empty this list.
        return er_entities::job::read::list(
            &client,
            Some(&org_row.id),
            Some(&d.id),
            state_filter,
            limit,
        )
        .await
        .map(|jobs| jobs.iter().map(er_entities::job::JobWire::from).collect())
        .map_err(|error| Box::new(pg_err(error)));
    }
    let store = state.store.lock().unwrap();
    Ok(store
        .jobs
        .iter()
        .rev()
        .filter(|j| j.org_id == org)
        .filter(|j| state_filter.is_none_or(|s| j.state == s))
        .take(usize::try_from(limit).unwrap_or(usize::MAX))
        .map(er_entities::job::JobWire::from)
        .collect())
}

/// A job of this dataset, or `None`. Jobs are stored per org, so a lookup by
/// id alone served another dataset's job under this dataset's path (#1013);
/// a dataset-less (org-level) job stays visible from every dataset, as the
/// provisioning job a new org hands back must be.
async fn dataset_job(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
    job_id: &str,
) -> Result<Option<Job>, tokio_postgres::Error> {
    Ok(pg::get_job(client, org_id, job_id)
        .await?
        .filter(|job| job.dataset_id.as_deref().is_none_or(|id| id == dataset_id)))
}

/// Viewer+: one job by id (`GET /v1/orgs/{org}/datasets/{ds}/jobs/{job_id}`), 404 if absent
/// or not this org's.
async fn get_job(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    if let Some(dsn) = &state.dsn {
        let client = match connect_pg(dsn).await {
            Ok(c) => c,
            Err(r) => return *r,
        };
        let org_row = match org_or_404(&client, &org).await {
            Ok(r) => r,
            Err(r) => return *r,
        };
        // Scope-correct before anything is served: an unknown dataset 404s.
        let d = match dataset_or_404(&client, &org_row, &ds).await {
            Ok(d) => d,
            Err(r) => return *r,
        };
        return match dataset_job(&client, &org_row.id, &d.id, &job_id).await {
            Ok(Some(job)) => {
                (StatusCode::OK, Json(er_entities::job::JobWire::from(&job))).into_response()
            }
            Ok(None) => (
                StatusCode::NOT_FOUND,
                Json(json!({ "detail": "no such job" })),
            )
                .into_response(),
            Err(e) => pg_err(e),
        };
    }
    let store = state.store.lock().unwrap();
    match store
        .jobs
        .iter()
        .find(|j| j.org_id == org && j.id == job_id)
    {
        Some(job) => (StatusCode::OK, Json(er_entities::job::JobWire::from(job))).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "detail": "no such job" })),
        )
            .into_response(),
    }
}

/// Steward+: cancel a job (`POST /v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/cancel`),
/// idempotent-ish: queued/running -> canceled.
async fn cancel_job(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    cancel_job_with_audit(principal, state, org, ds, job_id, None).await
}

async fn cancel_job_with_audit(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    job_id: String,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if let Some(dsn) = &state.dsn {
        let mut client = match connect_pg(dsn).await {
            Ok(c) => c,
            Err(r) => return *r,
        };
        // Scope the cancel to the org (404 if absent / another org's), then mark.
        let org_row = match org_or_404(&client, &org).await {
            Ok(r) => r,
            Err(r) => return *r,
        };
        // Scope-correct before anything is served: an unknown dataset 404s.
        let d = match dataset_or_404(&client, &org_row, &ds).await {
            Ok(d) => d,
            Err(r) => return *r,
        };
        let job = match dataset_job(&client, &org_row.id, &d.id, &job_id).await {
            Ok(Some(job)) => job,
            Ok(None) => return detail_err(StatusCode::NOT_FOUND, "no such job"),
            Err(error) => return pg_err(error),
        };
        let update = match staff_audit {
            Some(audit) => {
                async {
                    let tx = client.transaction().await?;
                    let updated = record_job_cancel(&tx, &org_row.id, job).await?;
                    if updated.is_some() {
                        audit.record(&tx).await?;
                        tx.commit().await?;
                    }
                    Ok::<_, tokio_postgres::Error>(updated)
                }
                .await
            }
            None => record_job_cancel(&client, &org_row.id, job).await,
        };
        return match update {
            Ok(Some(job)) => {
                if job.state == "canceled" {
                    let _ = webhook::emit_job_event(&client, &job, None).await;
                }
                (StatusCode::OK, Json(er_entities::job::JobWire::from(&job))).into_response()
            }
            Ok(None) => detail_err(
                StatusCode::CONFLICT,
                "the job is not cancelable (already terminal)",
            ),
            Err(error) => pg_err(error),
        };
    }
    let mut store = state.store.lock().unwrap();
    match store
        .jobs
        .iter_mut()
        .find(|j| j.org_id == org && j.id == job_id)
    {
        Some(job) => {
            job.state = "canceled".to_string();
            (StatusCode::OK, Json(er_entities::job::JobWire::from(&*job))).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "detail": "no such job" })),
        )
            .into_response(),
    }
}

// Known DAG kinds use the executor cancellation state machine. A legacy
// kind has no task pods to revoke, so it can be settled immediately.
async fn record_job_cancel(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    job: Job,
) -> Result<Option<Job>, tokio_postgres::Error> {
    if dags::JobKind::parse(&job.kind).is_some() {
        return Ok(er_entities::job::update::cancel(client, &job.id, org_id)
            .await?
            .into_iter()
            .next());
    }
    pg::mark(client, &job.id, "canceled").await?;
    Ok(Some(Job {
        state: "canceled".to_owned(),
        ..job
    }))
}

/// Steward+: requeue a failed/canceled job
/// (`POST /v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/resume`; the Python `{job_id}:resume`
/// action). 409 if the job isn't in a resumable state. Postgres-only (the
/// in-memory store has no resume path).
///
/// The method and path are kept on ONE doc line deliberately: the MCP tool
/// manifest derives them from these comments, and a path wrapped across two
/// lines parses as a path with a space in it.
async fn resume_job(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    resume_job_with_audit(principal, state, org, ds, job_id, None).await
}

async fn resume_job_with_audit(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    job_id: String,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "resume requires Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(d) => d,
        Err(r) => return *r,
    };
    match dataset_job(&client, &org_row.id, &d.id, &job_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, "no such job"),
        Err(e) => return pg_err(e),
    }
    let update = match staff_audit {
        Some(audit) => {
            async {
                let tx = client.transaction().await?;
                let replacement = pg::resume_job(&tx, &org_row.id, &job_id).await?;
                if replacement.is_some() {
                    audit.record(&tx).await?;
                    tx.commit().await?;
                }
                Ok::<_, tokio_postgres::Error>(replacement)
            }
            .await
        }
        None => pg::resume_job(&client, &org_row.id, &job_id).await,
    };
    match update {
        Ok(Some(replacement_id)) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "job.resume",
                &json!({ "job_id": job_id, "replacement_job_id": replacement_id }),
            )
            .await;
            (
                StatusCode::OK,
                Json(ResumeAccepted {
                    job_id: replacement_id,
                    state: "queued",
                }),
            )
                .into_response()
        }
        Ok(None) => detail_err(
            StatusCode::CONFLICT,
            "job is not resumable (not failed or canceled)",
        ),
        Err(e) => pg_err(e),
    }
}

/// Viewer: every try of every task of one job, in topological then try order,
/// archived tries included (`GET /v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks`). The
/// task ledger of batch-orchestration-design §4.2; rows exist once the DAG
/// planner runs (Phase 1 ships the ledger and this read before any executor).
async fn list_job_tasks(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, job_id)): Path<(String, String, String)>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    match task_ledger_for_dataset(&state, &org, &ds, &job_id).await {
        Ok(rows) => {
            let tasks = rows
                .iter()
                .map(er_entities::task_instance::TaskInstanceWire::from)
                .collect();
            Json(TaskList { tasks }).into_response()
        }
        Err(response) => *response,
    }
}

async fn task_ledger_for_dataset(
    state: &AppState,
    org: &str,
    ds: &str,
    job_id: &str,
) -> Result<Vec<er_entities::task_instance::TaskInstance>, Box<axum::response::Response>> {
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the task ledger requires Postgres",
        )));
    };
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = dataset_or_404(&client, &org_row, ds).await?;
    if dataset_job(&client, &org_row.id, &d.id, job_id)
        .await
        .map_err(|e| Box::new(pg_err(e)))?
        .is_none()
    {
        return Err(Box::new(detail_err(StatusCode::NOT_FOUND, "no such job")));
    }
    er_entities::task_instance::read::by_job(&client, &org_row.id, job_id)
        .await
        .map_err(|e| Box::new(pg_err(e)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearIn {
    /// Extra tries to grant the cleared task, over and above its budget.
    /// Zero re-runs it on its existing budget, which is the ordinary case.
    #[serde(default)]
    retries: Option<i64>,
    /// Re-run at a different resource class — the operator's escalation,
    /// distinct from the automatic OOM escalation (§5.5).
    #[serde(default)]
    resource_class: Option<String>,
}

/// Steward+: clear one task and everything downstream of it, so it re-runs
/// WITHOUT re-running the whole job
/// (`POST /v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks/{task_id}/clear`,
/// §5.4).
///
/// The closure is computed from the COMPILED graph, not from the request: a
/// caller naming one task gets that task plus its transitive downstream,
/// because re-running a stage without re-running what consumed it would leave
/// the lake describing two different runs. That is also why the task id is
/// validated against the job's own DAG — a typo must 404 rather than clear
/// nothing and report success.
///
/// Refused under a canceling job: a clear would hand new work to a job whose
/// pods are being torn down.
async fn clear_job_task(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, job_id, task_id)): Path<(String, String, String, String)>,
    // Optional, so a request with no body and no `content-type` resolves to
    // `None` — this route's ordinary case, "re-run on the task's existing
    // budget". The BFF omits the content-type when it has no body, so the two
    // agree.
    //
    // The TYPED extractor matters beyond ergonomics: `tests/mcp_manifest.rs`
    // derives the body's JSON Schema from it, so taking raw bytes here
    // advertised a bare object and told an MCP caller nothing about the
    // fields below. (That scan finds the first wrapped-body type after the
    // `fn`, so a comment naming one would shadow the real signature — which
    // is why this note spells none of them.)
    body: Option<Json<ClearIn>>,
) -> axum::response::Response {
    clear_job_task_response(
        principal,
        state,
        (org, ds, job_id, task_id),
        body.map(|Json(b)| b),
        None,
    )
    .await
}

async fn clear_job_task_response(
    principal: Principal,
    state: AppState,
    (org, ds, job_id, task_id): (String, String, String, String),
    input: Option<ClearIn>,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the task ledger requires Postgres",
        );
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(d) => d,
        Err(r) => return *r,
    };
    let job = match dataset_job(&client, &org_row.id, &d.id, &job_id).await {
        Ok(Some(j)) => j,
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, "no such job"),
        Err(e) => return pg_err(e),
    };
    let Some(kind) = crate::dags::JobKind::parse(&job.kind) else {
        return detail_err(
            StatusCode::CONFLICT,
            "this job's kind has no compiled graph, so it has no task to clear",
        );
    };
    let dag = crate::dags::dag_for(kind);
    let Some(index) = dag.nodes.iter().position(|n| n.task_id == task_id) else {
        return detail_err(
            StatusCode::NOT_FOUND,
            format!("'{task_id}' is not a task of kind '{}'", job.kind),
        );
    };
    // The closure: this task plus its transitive downstream — `er_dag` owns
    // that walk, so the server cannot compute a different answer than the
    // executor would.
    //
    // The probe answers `Present` for every reference, because THIS process
    // cannot open a lake (§3.5 draws that line at the lake, and the control
    // plane is on the wrong side of it). So the clear never drafts in extra
    // upstream work here. That is not a hole: §6.3 step 5 has the POD probe
    // each `LakeRef` through `Prober::snapshot_exists` before it runs, so a
    // genuinely expired upstream surfaces as the cleared task's own
    // `precondition` failure — visible, attributed, and retryable by a wider
    // clear — rather than being silently guessed at from here.
    let plan = er_dag::clear_closure(&dag, &[index], true, |_| {
        er_dag::ReferenceExistence::Present
    });
    let closure: Vec<String> = plan
        .must_run
        .iter()
        .map(|&i| dag.nodes[i].task_id.to_string())
        .collect();
    let retries = input.as_ref().and_then(|b| b.retries).unwrap_or(0);
    let resource_class = input.as_ref().and_then(|b| b.resource_class.as_deref());
    match taskpg::clear_with_options(
        &mut client,
        &org_row.id,
        &job_id,
        &closure,
        taskpg::ClearOptions {
            retries,
            resource_class,
            image_digest: job.image_digest.as_deref(),
            audit,
        },
    )
    .await
    {
        Ok(cleared) => (
            StatusCode::ACCEPTED,
            // What was cleared, and what each arm of the clear did — three
            // arms, because a live row rotates, a terminal row gets a
            // successor, and a pending row resets in place (§5.4).
            Json(ClearAccepted {
                cleared: closure,
                // Empty from this process by construction (see the probe
                // above); carried anyway so the shape does not change when
                // the demand resolution gains a lake-side answer.
                demanded_upstream: plan
                    .demanded_upstream
                    .iter()
                    .map(|&i| dag.nodes[i].task_id.to_string())
                    .collect(),
                reopened: cleared.job.is_some(),
                reset: cleared.reset.len(),
                restarting: cleared.restarting.len(),
                rotated: cleared.rotated.len(),
            }),
        )
            .into_response(),
        Err(taskpg::ClearError::Canceling) => detail_err(
            StatusCode::CONFLICT,
            "the job is canceling; a clear under a cancel is refused",
        ),
        Err(taskpg::ClearError::Pg(e)) => pg_err(e),
    }
}

/// Who the attempt channel authenticated as (§6.4).
enum AttemptIdentity {
    /// The per-attempt fallback token: hash match against the row. Pod
    /// identity then comes from the request body, as before.
    Fallback,
    /// The projected ServiceAccount token: Kubernetes proved which pod is
    /// speaking, and `pod_name`/`pod_uid` come from these claims, never from
    /// the body (§6.3 step 3).
    Pod(satoken::PodClaims),
}

impl AttemptIdentity {
    /// The fencing `pod_uid`: the claims' when the platform proved it, the
    /// body's under the fallback token.
    fn pod_uid<'a>(&'a self, from_body: &'a str) -> &'a str {
        match self {
            AttemptIdentity::Pod(claims) => &claims.pod_uid,
            AttemptIdentity::Fallback => from_body,
        }
    }
}

/// Authenticate an attempt-channel call (§6.4): a bearer SHAPED like a JWT is
/// verified offline against the cluster key set and bound to this attempt by
/// the pod name's Job-name prefix — and is never hashed, so a forged token
/// cannot choose the weaker path. Anything else is the per-attempt fallback
/// token `claim_launch` minted, hashed and compared constant-time against the
/// row. Returns the retry lineage, current try first
/// (`task_instance/read/retry_lineage.sql`), and who the caller proved to be.
async fn attempt_authorized(
    client: &tokio_postgres::Client,
    state: &AppState,
    attempt_id: &str,
    headers: &axum::http::HeaderMap,
) -> Result<
    (
        Vec<er_entities::task_instance::TaskInstance>,
        AttemptIdentity,
    ),
    Box<axum::response::Response>,
> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty());
    let Some(token) = token else {
        return Err(Box::new(
            unauthorized("missing attempt token").into_response(),
        ));
    };
    let lineage = er_entities::task_instance::read::retry_lineage(client, attempt_id)
        .await
        .map_err(|e| Box::new(pg_err(e)))?;
    if lineage.is_empty() {
        return Err(Box::new(detail_err(
            StatusCode::NOT_FOUND,
            "no such attempt",
        )));
    }
    if satoken::looks_like_jwt(token) {
        let Some(verifier) = state.sa_verifier.as_deref() else {
            return Err(Box::new(
                unauthorized(
                    "a ServiceAccount token was presented, but this server holds no cluster key set",
                )
                .into_response(),
            ));
        };
        let claims = match verifier.verify(token).await {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(er.attempt_id = %attempt_id, error = %errfmt::chain(&e), "verifying the service-account token failed");
                return Err(Box::new(
                    unauthorized("the ServiceAccount token does not verify").into_response(),
                ));
            }
        };
        // Bind the attempt: the Job name is a pure function of the attempt key
        // (§4.2), a Job's pods are named `<job>-<suffix>`, and the trailing
        // dash keeps `…-l1` from matching an `…-l10` pod.
        //
        // This also excluded the literal `inproc`, the legacy arm's synthetic
        // launch identity. Nothing writes that name now (#645), and the prefix
        // match would have refused it anyway — no Job yields a pod called
        // `inproc-…`.
        let bound = lineage[0]
            .k8s_job_name
            .as_deref()
            .is_some_and(|job| claims.pod_name.starts_with(&format!("{job}-")));
        if !bound {
            return Err(Box::new(
                unauthorized("the token's pod is not this attempt's launch").into_response(),
            ));
        }
        return Ok((lineage, AttemptIdentity::Pod(claims)));
    }
    let presented = pg::hash_secret(token);
    let authorized = lineage[0]
        .token_hash
        .as_deref()
        .is_some_and(|stored| ct_eq(stored.as_bytes(), presented.as_bytes()));
    if !authorized {
        return Err(Box::new(
            unauthorized("the attempt token does not match this attempt").into_response(),
        ));
    }
    Ok((lineage, AttemptIdentity::Fallback))
}

/// `GET /v1/internal/attempts/{attempt_id}`: everything a remote attempt
/// needs to run its task, read once at pod start.
#[derive(Serialize, utoipa::ToSchema)]
struct WorkOrder {
    org_id: String,
    dataset_id: Option<String>,
    job_id: String,
    run_id: String,
    kind: String,
    task_id: String,
    try_number: i64,
    state: String,
    resource_class: Option<String>,
    segment: Option<String>,
    trigger_rule: String,
    max_tries: i64,
    input: Option<Value>,
    params: Value,
    structural_fingerprint: Option<String>,
    /// The attempt's task chain, current first.
    lineage: Vec<String>,
    /// The lake connection env the task opens.
    lake_env: Value,
    drop_root: Option<String>,
    /// The tenant's active models, for scoring tasks.
    #[schema(value_type = Vec<Object>)]
    models: Vec<crate::runctx::ActiveModelSpec>,
    /// `(rec_a_key, rec_b_key)` verdict pairs, for a train task.
    #[schema(value_type = Vec<Vec<String>>)]
    labels: Vec<(String, String)>,
    /// Salesforce credentials and watermark for an extract task, the
    /// deployment model key for an `ai_review` adjudicate task; null
    /// otherwise.
    connection: Value,
}

/// The work order for one claimed attempt
/// (`GET /v1/internal/attempts/{attempt_id}`): identity, the pinned input, the
/// job's params, the retry lineage the ledger probe matches on, and the
/// tenant's lake env (§6.3 step 1). Machine-to-machine: per-attempt token, not
/// a principal; the BFF never forwards `/v1/internal/*`.
async fn attempt_work_order(
    State(state): State<AppState>,
    Path(attempt_id): Path<String>,
    headers: axum::http::HeaderMap,
) -> axum::response::Response {
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the attempt channel requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let (lineage, _identity) =
        match attempt_authorized(&client, &state, &attempt_id, &headers).await {
            Ok(l) => l,
            Err(r) => return *r,
        };
    let current = &lineage[0];
    let job = match pg::get_job(&client, &current.org_id, &current.job_id).await {
        Ok(Some(j)) => j,
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, "no job behind this attempt"),
        Err(e) => return pg_err(e),
    };
    // The job's DATASET env, not the org's: each dataset is its own lake, so a
    // pod handed the org-level env for a dataset job would open the wrong one.
    // Same resolver the in-process dispatcher uses (`pg::lake_env_for_job`).
    let (mut lake_env, drop_root) = match pg::get_org_by_id(&client, &current.org_id).await {
        Ok(Some(org)) => {
            match pg::lake_env_for_job(&client, &org, job.dataset_id.as_deref()).await {
                Ok(Some(pair)) => pair,
                Ok(None) => {
                    return detail_err(StatusCode::CONFLICT, "the job's dataset no longer exists");
                }
                Err(e) => return pg_err(e),
            }
        }
        Ok(None) => (serde_json::Value::Null, None),
        Err(e) => return pg_err(e),
    };
    if source_activation::bind_configuration(&client, &job, drop_root.as_deref(), &mut lake_env)
        .await
        .is_err()
    {
        return detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "the accepted configuration is unavailable",
        );
    }
    // The model registry, resolved HERE because the pod holds no
    // control-plane credential (§6.4) and therefore cannot read it. The
    // dataset's own active versions only: each dataset trains and scores
    // against its own corpus. `runctx::RunContext::resolve` turns these plus
    // the lake env and params into everything a stage needs, and the legacy
    // in-process arm calls the same function with the same rows — so the two
    // executors cannot disagree about what a job means.
    //
    // By the job's DATASET id (#1731). This passed the ORG id: the statement
    // takes its scope as a bare `&str` named `dataset_id`, so it compiled and
    // matched nothing, every order carried no models, and every run fell back
    // to the env's `ER_MODEL_PATH`, even for a dataset whose own model was
    // active. An org-level job (no dataset) scores nothing.
    let model_scope = job.dataset_id.as_deref().unwrap_or(&current.org_id);
    let models: Vec<crate::runctx::ActiveModelSpec> =
        match pg::active_models(&client, model_scope).await {
            Ok(rows) => rows
                .into_iter()
                .map(|m| crate::runctx::ActiveModelSpec {
                    name: m.name,
                    version: m.version,
                    model_json: m.model_json,
                    model_version_label: m.model_version_label,
                    tf_snapshot_id: m.tf_snapshot_id,
                })
                .collect(),
            Err(e) => return pg_err(e),
        };
    // A training pass learns from the tenant's MATCH labels, which live in
    // Postgres the pod cannot read (§6.4). Filtered here, and only for the one
    // kind that trains: every other order would carry the payload for nothing.
    // A read failure degrades to EM-only rather than failing the attempt —
    // which is exactly what the in-process arm does.
    let labels: Vec<(String, String)> = if job.kind == "train" {
        // The DATASET's labels. `read::all` takes its scope as a bare `&str`
        // named `dataset_id`, so passing the org id compiled and matched
        // nothing — and "no rows" is indistinguishable here from "this tenant
        // has no labels", which is why the m estimate silently fell back to
        // EM-only on every train. Same idiom as everywhere else: the dataset
        // when the job names one, the org id for a pre-dataset row.
        let scope = job.dataset_id.as_deref().unwrap_or(&current.org_id);
        match er_entities::pair_label::read::all(&client, scope).await {
            Ok(rows) => rows
                .into_iter()
                .filter(|l| l.verdict == "match" && l.origin != "llm")
                .map(|l| (l.rec_a_key, l.rec_b_key))
                .collect(),
            Err(e) => {
                tracing::warn!(error = %e, "reading labels failed; the train falls back to EM");
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    // An extract pulls from Salesforce with a credential only Postgres holds
    // (§6.4, the `models`/`labels` precedent). Resolved per attempt rather
    // than frozen at enqueue so a rotated secret takes effect on the next try,
    // and the instance URL is re-checked against the outbound-URL guard HERE —
    // registration already checked it, but DNS can change between the two,
    // which is exactly the webhook delivery path's reasoning.
    let connection: Value = if job.kind == "extract" {
        let request = match crate::extract_params::ExtractRequest::from_params(&job.params) {
            Ok(r) => r,
            Err(m) => return detail_err(StatusCode::CONFLICT, m),
        };
        let Some(dataset_id) = job.dataset_id.as_deref() else {
            return detail_err(StatusCode::CONFLICT, "an extract job must name a dataset");
        };
        let row = match pg::salesforce_connection_credential(
            &client,
            &current.org_id,
            &request.connection_id,
        )
        .await
        {
            Ok(Some(row)) => row,
            Ok(None) => {
                return detail_err(
                    StatusCode::CONFLICT,
                    "the job's salesforce connection no longer exists",
                );
            }
            Err(e) => return pg_err(e),
        };
        if let Err(rejection) = urlguard::check(&row.instance_url, urlguard::Egress::Guarded).await
        {
            return detail_err(
                StatusCode::CONFLICT,
                format!("the connection's instance URL is refused: {rejection}"),
            );
        }
        // The watermark rides beside the credential; a read failure degrades
        // to a full pull, which is correct and at worst re-extracts rows the
        // landing upserts anyway.
        let watermark =
            er_entities::sf_extract_cursor::read::get(&client, dataset_id, &request.source)
                .await
                .ok()
                .and_then(|rows| rows.into_iter().next())
                .and_then(|c| c.watermark);
        json!({
            "instance_url": row.instance_url,
            "client_id": row.client_id,
            "client_secret": row.client_secret,
            "api_version": row.api_version,
            "watermark": watermark,
        })
    } else if job.kind == ai_review::KIND && current.task_id == "adjudicate" {
        // The deployment's model key, for the one task that calls the model
        // (#1613). Resolved per attempt like the Salesforce credential above,
        // so a rotated key takes effect on the next try — and never through
        // the task template, which carries no secret by design. Null when the
        // deployment holds none; the pod then refuses, naming the variable.
        state
            .anthropic
            .as_ref()
            .map_or(Value::Null, ai_review::Deployment::connection)
    } else if job.kind == "merge_preview" {
        // The preview pod's Postgres context (#993): it cannot reach Postgres,
        // so policies, provenance and the checkpoint ride in the order —
        // resolved per attempt, so a policy replaced between tries applies.
        let Some(dataset_id) = job.dataset_id.as_deref() else {
            return detail_err(
                StatusCode::CONFLICT,
                "a merge_preview job must name a dataset",
            );
        };
        match pg::preview_context(&client, &current.org_id, dataset_id).await {
            Ok(context) => serde_json::to_value(context).unwrap_or(Value::Null),
            Err(e) => return pg_err(e),
        }
    } else {
        Value::Null
    };
    let order = WorkOrder {
        org_id: current.org_id.clone(),
        dataset_id: job.dataset_id.clone(),
        job_id: current.job_id.clone(),
        // jobs.id == run_id is load-bearing (§4.1); planning writes it.
        run_id: job.run_id.clone().unwrap_or_else(|| job.id.clone()),
        kind: job.kind.clone(),
        task_id: current.task_id.clone(),
        try_number: current.try_number,
        state: current.state.clone(),
        resource_class: current.resource_class.clone(),
        segment: current.segment.clone(),
        trigger_rule: current.trigger_rule.clone(),
        max_tries: current.max_tries,
        input: current.input.clone(),
        params: job.params.clone(),
        structural_fingerprint: job.structural_fingerprint.clone(),
        lineage: lineage.iter().map(|t| t.id.clone()).collect(),
        lake_env,
        // The delivery root is a dataset/org COLUMN, not an env key, so it
        // rides beside the env rather than inside it.
        drop_root,
        models,
        labels,
        connection,
    };
    (StatusCode::OK, Json::<WorkOrder>(order)).into_response()
}

#[derive(Deserialize)]
struct AttemptStart {
    k8s_job_name: String,
    pod_uid: String,
    #[serde(default)]
    pod_name: Option<String>,
    #[serde(default)]
    node_name: Option<String>,
    #[serde(default)]
    image_digest: Option<String>,
}

/// The pod's first report
/// (`POST /v1/internal/attempts/{attempt_id}/start`): `queued → running`,
/// recording the pod identity. A retry from the same pod returns the running
/// row without resetting its start time. Zero rows means a stale pod — a
/// different launch or a finished attempt — and the caller exits 3 (§6.3 step 3).
async fn attempt_start(
    State(state): State<AppState>,
    Path(attempt_id): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<AttemptStart>,
) -> axum::response::Response {
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the attempt channel requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let identity = match attempt_authorized(&client, &state, &attempt_id, &headers).await {
        Ok((_, identity)) => identity,
        Err(r) => return *r,
    };
    // Pod identity comes from the verified claims when the platform proved
    // it, and from the body only under the fallback token (§6.3 step 3).
    let (pod_name, pod_uid) = match &identity {
        AttemptIdentity::Pod(claims) => (Some(claims.pod_name.as_str()), claims.pod_uid.as_str()),
        AttemptIdentity::Fallback => (body.pod_name.as_deref(), body.pod_uid.as_str()),
    };
    match er_entities::task_instance::update::start(
        &client,
        pod_name,
        pod_uid,
        body.node_name.as_deref(),
        body.image_digest.as_deref(),
        &attempt_id,
        &body.k8s_job_name,
    )
    .await
    {
        Ok(rows) => rows.into_iter().next().map_or_else(
            || {
                detail_err(
                    StatusCode::CONFLICT,
                    "stale start: the attempt is not queued under this launch",
                )
            },
            |row| {
                (
                    StatusCode::OK,
                    Json(er_entities::task_instance::TaskInstanceWire::from(&row)),
                )
                    .into_response()
            },
        ),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
struct AttemptHeartbeat {
    pod_uid: String,
    #[serde(default)]
    counters: Option<serde_json::Value>,
}

/// The 30 s liveness report
/// (`POST /v1/internal/attempts/{attempt_id}/heartbeat`). Zero rows is the
/// FENCE: the pod rolls back its last write-back instead of committing (§6.3
/// step 6).
async fn attempt_heartbeat(
    State(state): State<AppState>,
    Path(attempt_id): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<AttemptHeartbeat>,
) -> axum::response::Response {
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the attempt channel requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let identity = match attempt_authorized(&client, &state, &attempt_id, &headers).await {
        Ok((_, identity)) => identity,
        Err(r) => return *r,
    };
    match er_entities::task_instance::update::heartbeat(
        &client,
        body.counters.as_ref(),
        &attempt_id,
        identity.pod_uid(&body.pod_uid),
    )
    .await
    {
        Ok(rows) => rows.into_iter().next().map_or_else(
            || {
                detail_err(
                    StatusCode::CONFLICT,
                    "fenced: the attempt is no longer running as this pod",
                )
            },
            |row| {
                (
                    StatusCode::OK,
                    Json(er_entities::task_instance::TaskInstanceWire::from(&row)),
                )
                    .into_response()
            },
        ),
        Err(e) => pg_err(e),
    }
}

/// One write-ahead step of a remote execution attempt
/// (`POST /v1/internal/attempts/{attempt_id}/remote`): acquire the dataset
/// fence, journal the session or a request id before it is sent, note an
/// unknown outcome, or release with an established one. Scope comes from the
/// authenticated task, never the body. Zero rows is the FENCE: the pod must not
/// start the remote effect it was about to journal (#1133).
async fn attempt_remote(
    State(state): State<AppState>,
    Path(attempt_id): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<remote_attempts::AttemptRemote>,
) -> axum::response::Response {
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the attempt channel requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let identity = match attempt_authorized(&client, &state, &attempt_id, &headers).await {
        Ok((_, identity)) => identity,
        Err(r) => return *r,
    };
    let journal = match body.parse() {
        Ok(journal) => journal,
        Err(message) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
    };
    let pod_uid = identity.pod_uid(journal.claimed_pod()).to_owned();
    match remote_attempts::record(&client, &attempt_id, &pod_uid, &journal).await {
        Ok(None) => (StatusCode::OK, Json(json!({ "recorded": true }))).into_response(),
        Ok(Some(detail)) => detail_err(StatusCode::CONFLICT, detail),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
struct AttemptFinish {
    /// `succeeded | skipped | failed | interrupted` — the terminal-record
    /// states of §6.3 step 7.
    state: String,
    pod_uid: String,
    #[serde(default)]
    outcome: Option<String>,
    #[serde(default)]
    output: Option<serde_json::Value>,
    #[serde(default)]
    snapshot_start: Option<i64>,
    #[serde(default)]
    snapshot_end: Option<i64>,
    #[serde(default)]
    counters: Option<serde_json::Value>,
    #[serde(default)]
    exit_code: Option<i64>,
    #[serde(default)]
    error_class: Option<String>,
    #[serde(default)]
    error_detail: Option<String>,
    #[serde(default)]
    termination_reason: Option<String>,
}

/// A failed attempt's settlement: the archived try and, when the task still
/// has tries left, the queued successor.
#[derive(Serialize, utoipa::ToSchema)]
struct AttemptRetried {
    archived: er_entities::task_instance::TaskInstanceWire,
    retry: Option<er_entities::task_instance::TaskInstanceWire>,
}

/// The pod's terminal report
/// (`POST /v1/internal/attempts/{attempt_id}/finish`): success and skip run
/// `finish.sql`; a failure runs the `fail_or_retry` pair (archive + budgeted
/// successor); `interrupted` records evidence and no verdict — the watch rules
/// once the pod is terminal (§4.5, §5.6). The fused-segment `next` hand-off
/// arrives with the executor in Phase 2.
async fn attempt_finish(
    State(state): State<AppState>,
    Path(attempt_id): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<AttemptFinish>,
) -> axum::response::Response {
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the attempt channel requires Postgres",
        );
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let (lineage, identity) = match attempt_authorized(&client, &state, &attempt_id, &headers).await
    {
        Ok(l) => l,
        Err(r) => return *r,
    };
    let current = lineage.into_iter().next().expect("lineage is non-empty");
    match body.state.as_str() {
        "succeeded" | "skipped" => {
            // The pod holds no control-plane credential (§6.4), so a
            // reconcile_schema task's tenant-state report lands here, from its
            // output document. BOTH receipts that reconcile a lake. `lake_init`
            // emits `lake_initialized`, and filtering only on
            // `schema_reconciled` meant a provisioned tenant never got a
            // `tenant_schema_states` row — the one table the deploy report and
            // the drift check consult so they do not have to open a lake.
            let schema_doc = body
                .output
                .as_ref()
                .filter(|o| o["plan"] == "schema_reconciled" || o["plan"] == "lake_initialized")
                .map(|o| o["doc"].clone());
            // The finish and the position it reports commit in ONE transaction:
            // a 200 means both are durable, so dependent reporting can never
            // observe a settled task whose position is not yet recorded, and a
            // refused finish publishes nothing. A position write that fails
            // rolls the finish back too, so the pod's finish protocol retries
            // rather than losing the report.
            let tx = match client.transaction().await {
                Ok(tx) => tx,
                Err(e) => return pg_err(e),
            };
            let finished = er_entities::task_instance::update::finish(
                &tx,
                body.state == "skipped",
                body.outcome.as_deref().unwrap_or("done"),
                body.output.as_ref(),
                body.snapshot_start,
                body.snapshot_end,
                body.counters.as_ref(),
                body.exit_code,
                &attempt_id,
                identity.pod_uid(&body.pod_uid),
            )
            .await;
            match finished {
                Ok(rows) => match rows.into_iter().next() {
                    Some(row) => {
                        if let Some(doc) = schema_doc {
                            let status = doc["status"].as_str().unwrap_or("errored").to_string();
                            let hash = doc["catalog_hash"].as_str().unwrap_or("").to_string();
                            let detail = doc["detail"].as_str().unwrap_or("").to_string();
                            if let Err(e) = crate::schema::record_tenant_state(
                                &tx,
                                &row.org_id,
                                row.dataset_id.as_deref(),
                                &status,
                                &hash,
                                Some(&detail),
                            )
                            .await
                            {
                                return pg_err(e);
                            }
                        }
                        if let Err(e) = tx.commit().await {
                            return pg_err(e);
                        }
                        ops::task_completed(&row);
                        (
                            StatusCode::OK,
                            Json(er_entities::task_instance::TaskInstanceWire::from(&row)),
                        )
                            .into_response()
                    }
                    None => detail_err(
                        StatusCode::CONFLICT,
                        "stale finish: the attempt is no longer running as this pod",
                    ),
                },
                Err(e) => pg_err(e),
            }
        }
        "failed" => {
            let class = body.error_class.as_deref().unwrap_or("internal");
            let retryable = matches!(
                class,
                "transient_io" | "lock_conflict" | "infrastructure" | "resources"
            );
            let backoff = if current.kind == "control" {
                taskpg::CONTROL_BACKOFF
            } else {
                taskpg::POD_BACKOFF
            };
            let failure = taskpg::TaskFailure {
                terminal_state: if class == "timeout" {
                    "timed_out"
                } else {
                    "failed"
                },
                retryable,
                escalate: class == "resources",
                exit_code: body.exit_code,
                termination_reason: body.termination_reason.as_deref(),
                error_class: Some(class),
                error_detail: body.error_detail.as_deref(),
                k8s_job_name: current.k8s_job_name.as_deref(),
                backoff,
            };
            // A FAILED schema reconcile still has a tenant position to record.
            //
            // The success branch above writes `tenant_schema_states` from the
            // task's output doc, and a failing task publishes no output — so a
            // breaking lake left the tenant's recorded position at whatever the
            // last good sweep said, which is `current`. The deploy report and
            // the drift check read that table precisely so they do not have to
            // open a lake, and they were being told a breaking tenant was fine.
            //
            // The legacy arm recorded this outcome "whatever it was", in as many
            // words; the task path recorded it only on success. `status` comes
            // from the failure text the same way `schema::tenant_state` derives
            // it, so ERR_SCHEMA_BREAKING reads `breaking` and anything else
            // `errored`. The write rides the settlement's OWN transaction: the
            // archive and the position commit or roll back together, so the
            // sweep can never settle the task and read a stale position, a
            // refused (stale) report publishes nothing, and a failed write
            // leaves the attempt retryable instead of silently dropped.
            let schema_position =
                if matches!(current.task_id.as_str(), "reconcile_schema" | "lake_init") {
                    let detail = body.error_detail.clone().unwrap_or_default();
                    let status = if detail.contains("ERR_SCHEMA_BREAKING") {
                        "breaking"
                    } else {
                        "errored"
                    };
                    Some((status, detail))
                } else {
                    None
                };
            let tx = match client.transaction().await {
                Ok(tx) => tx,
                Err(e) => return pg_err(e),
            };
            match taskpg::fail_or_retry_task_in(&tx, &attempt_id, &failure).await {
                Ok((Some(archived), successor)) => {
                    if let Some((status, detail)) = schema_position
                        && let Err(e) = crate::schema::record_tenant_state(
                            &tx,
                            &current.org_id,
                            current.dataset_id.as_deref(),
                            status,
                            "",
                            Some(&detail),
                        )
                        .await
                    {
                        return pg_err(e);
                    }
                    if let Err(e) = tx.commit().await {
                        return pg_err(e);
                    }
                    taskpg::note_settled(Some(&archived), successor.as_ref());
                    (
                        StatusCode::OK,
                        Json(AttemptRetried {
                            archived: er_entities::task_instance::TaskInstanceWire::from(&archived),
                            retry: successor
                                .as_ref()
                                .map(er_entities::task_instance::TaskInstanceWire::from),
                        }),
                    )
                        .into_response()
                }
                Ok((None, _)) => detail_err(
                    StatusCode::CONFLICT,
                    "stale failure report: the attempt is not live under this launch",
                ),
                Err(e) => pg_err(e),
            }
        }
        "interrupted" => {
            match er_entities::task_instance::update::note_interruption(
                &client,
                body.termination_reason.as_deref().unwrap_or("sigterm"),
                body.counters.as_ref(),
                &attempt_id,
                identity.pod_uid(&body.pod_uid),
            )
            .await
            {
                Ok(rows) => rows.into_iter().next().map_or_else(
                    || {
                        detail_err(
                            StatusCode::CONFLICT,
                            "stale interruption: the attempt is not live as this pod",
                        )
                    },
                    |row| {
                        (
                            StatusCode::OK,
                            Json(er_entities::task_instance::TaskInstanceWire::from(&row)),
                        )
                            .into_response()
                    },
                ),
                Err(e) => pg_err(e),
            }
        }
        other => detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown terminal state '{other}'"),
        ),
    }
}

/// The job-state vocabulary, for validating the `?state` filter.
const JOB_STATES: [&str; 7] = [
    "queued",
    "dispatching",
    "running",
    "canceling",
    "succeeded",
    "failed",
    "canceled",
];

/// The query parameters of `jobs_global`.
#[derive(Debug, Clone, Default, Deserialize)]
struct JobsGlobalQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Only this org's entries (operator feed).
    org: Option<String>,
    /// Only items in this state.
    state: Option<String>,
}

impl JobsGlobalQuery {
    fn invalid_state(&self) -> Option<String> {
        self.state
            .as_ref()
            .filter(|state| !JOB_STATES.contains(&state.as_str()))
            .map(|state| format!("unknown state '{state}'"))
    }
}

async fn select_operator_jobs(
    client: &tokio_postgres::Client,
    params: &JobsGlobalQuery,
) -> Result<Vec<Job>, tokio_postgres::Error> {
    let org_id = match params.org.as_deref() {
        Some(name) => match pg::org_id_by_name(client, name).await? {
            Some(id) => Some(id),
            None => return Ok(Vec::new()),
        },
        None => None,
    };
    let limit = read::parse_limit(params.limit.as_deref());
    pg::list_jobs_all(client, org_id.as_deref(), params.state.as_deref(), limit).await
}

/// Operator: the cross-org queue view (`GET /v1/jobs`), optional `org`/`state`
/// filters, newest first. A bare array.
async fn jobs_global(
    principal: Principal,
    State(state): State<AppState>,
    Query(params): Query<JobsGlobalQuery>,
) -> impl IntoResponse {
    if let Err(e) = operator_only(&principal) {
        return e.into_response();
    }
    if let Some(detail) = params.invalid_state() {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, detail);
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "job console requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    match select_operator_jobs(&client, &params).await {
        Ok(jobs) => Json::<Vec<er_entities::job::JobWire>>(
            jobs.iter().map(er_entities::job::JobWire::from).collect(),
        )
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Read the audit ledger from a request's query params, newest first.
async fn audit_feed(
    client: &tokio_postgres::Client,
    org: Option<&str>,
    params: &AuditIndexQuery,
) -> Result<Vec<pg::AuditEntry>, Box<axum::response::Response>> {
    let filters = pg::AuditFilters {
        action: params.action.as_deref(),
        actor: params.actor.as_deref(),
        since: params.since.as_deref(),
        until: params.until.as_deref(),
    };
    let before_id = params
        .before_id
        .as_ref()
        .and_then(|s| s.parse::<i64>().ok());
    let limit = params
        .limit
        .as_ref()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    pg::audit_rows(client, org, &filters, before_id, limit)
        .await
        .map_err(|e| Box::new(pg_err(e)))
}

/// The `format=csv` arm of the audit feeds: the same page the JSON arm would
/// list, as text/csv. Split from the handlers so both share one export; the
/// JSON arm stays inline in each handler because the envelope gate classifies
/// handlers by reading their own `Json(...)` call.
fn audit_csv_response(rows: &[pg::AuditEntry]) -> axum::response::Response {
    let rows: Vec<Value> = rows
        .iter()
        .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        .collect();
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8")],
        read::audit_csv(&rows),
    )
        .into_response()
}

/// The query parameters of `audit_global`.
#[derive(Debug, Clone, Default, Deserialize)]
struct AuditGlobalQuery {
    /// Only entries with this action.
    action: Option<String>,
    /// Only entries by this actor.
    actor: Option<String>,
    /// Keyset cursor: only entries with a smaller id; an integer.
    before_id: Option<String>,
    /// `csv` for a text/csv export; JSON otherwise.
    format: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Only this org's entries (operator feed).
    org: Option<String>,
    /// Inclusive lower bound on the timestamp (any form `timestamptz` accepts).
    since: Option<String>,
    /// Exclusive upper bound on the timestamp.
    until: Option<String>,
}

/// Operator: the cross-tenant audit feed (`GET /v1/audit`), optional
/// `org`/`action`/`actor`/`since`/`until`/`before_id` filters; `format=csv`
/// exports the same page.
async fn audit_global(
    principal: Principal,
    State(state): State<AppState>,
    Query(params): Query<AuditGlobalQuery>,
) -> impl IntoResponse {
    if let Err(e) = operator_only(&principal) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "audit requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let feed = AuditIndexQuery {
        action: params.action.clone(),
        actor: params.actor.clone(),
        before_id: params.before_id.clone(),
        format: params.format.clone(),
        limit: params.limit.clone(),
        since: params.since.clone(),
        until: params.until.clone(),
    };
    match audit_feed(&client, params.org.as_deref(), &feed).await {
        Ok(rows) => {
            if params.format.as_deref() == Some("csv") {
                return audit_csv_response(&rows);
            }
            Json::<Vec<pg::AuditEntry>>(rows).into_response()
        }
        Err(r) => *r,
    }
}

/// The query parameters of `audit_index`.
#[derive(Debug, Clone, Default, Deserialize)]
struct AuditIndexQuery {
    /// Only entries with this action.
    action: Option<String>,
    /// Only entries by this actor.
    actor: Option<String>,
    /// Keyset cursor: only entries with a smaller id; an integer.
    before_id: Option<String>,
    /// `csv` for a text/csv export; JSON otherwise.
    format: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Inclusive lower bound on the timestamp (any form `timestamptz` accepts).
    since: Option<String>,
    /// Exclusive upper bound on the timestamp.
    until: Option<String>,
}

/// Admin+: an org's audit feed (`GET /v1/orgs/{org}/audit`), optional
/// `action`/`actor`/`since`/`until`/`before_id` filters; `format=csv` exports
/// the same page.
async fn audit_index(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Query(params): Query<AuditIndexQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "audit requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    match pg::org_exists(&client, &org).await {
        Ok(true) => {}
        Ok(false) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    }
    match audit_feed(&client, Some(&org), &params).await {
        Ok(rows) => {
            if params.format.as_deref() == Some("csv") {
                return audit_csv_response(&rows);
            }
            Json::<Vec<pg::AuditEntry>>(rows).into_response()
        }
        Err(r) => *r,
    }
}

#[derive(Deserialize)]
struct ResourcesIn {
    #[serde(default)]
    duckdb_threads: Option<i64>,
    #[serde(default)]
    duckdb_memory_limit: Option<String>,
}

impl ResourcesIn {
    fn patch(&self) -> Value {
        let mut updates = serde_json::Map::new();
        if let Some(threads) = self.duckdb_threads {
            updates.insert("ER_DUCKDB_THREADS".to_string(), json!(threads.to_string()));
        }
        if let Some(memory) = self
            .duckdb_memory_limit
            .as_ref()
            .filter(|value| !value.is_empty())
        {
            updates.insert("ER_DUCKDB_MEMORY_LIMIT".to_string(), json!(memory));
        }
        Value::Object(updates)
    }
}

async fn apply_org_resources(
    client: &impl tokio_postgres::GenericClient,
    org: &str,
    patch: &Value,
) -> Result<Option<OrgResources>, pg::EnvWriteError> {
    let Some(row) = er_entities::org::read::by_name(client, org)
        .await?
        .into_iter()
        .next()
        .filter(|org| org.state != "purging")
    else {
        return Ok(None);
    };
    pg::merge_org_env(client, org, patch).await?;
    // Runs use their dataset's environment. Apply both settings in one transaction.
    pg::merge_dataset_envs(client, &row.id, patch).await?;
    Ok(er_entities::org::read::by_name(client, org)
        .await?
        .first()
        .map(|row| OrgResources::of(&row.env)))
}

/// Operator: set an org's DuckDB parallelism knobs
/// (`PATCH /v1/orgs/{org}/resources`), merged into its `env`. 422 if neither
/// field is given; returns the resulting `resources` view.
async fn update_resources(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<ResourcesIn>,
) -> impl IntoResponse {
    if let Err(e) = operator_only(&principal) {
        return e.into_response();
    }
    let patch = body.patch();
    if patch.as_object().is_none_or(serde_json::Map::is_empty) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "provide duckdb_threads and/or duckdb_memory_limit",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "org registry requires Postgres",
        );
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(error) => return pg_err(error),
    };
    match apply_org_resources(&tx, &org, &patch).await {
        Ok(Some(resources)) => match tx.commit().await {
            Ok(()) => Json::<OrgResources>(resources).into_response(),
            Err(error) => pg_err(error),
        },
        Ok(None) => detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(error) => env_write_err(error),
    }
}

/// Resolve `{org}/{ds}` to the dataset's row, or a ready error response (404
/// for either level — scope-safe both ways — 501 without Postgres, 500 on a
/// read failure). Every dataset-scoped lake handler starts here.
async fn dataset_for_lake(
    state: &AppState,
    org: &str,
    ds: &str,
) -> Result<pg::DatasetDetail, Box<axum::response::Response>> {
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "read API requires Postgres",
        )));
    };
    let client = connect_pg(dsn).await.map_err(|r| Box::new(*r))?;
    let org_row = match pg::get_org(&client, org).await {
        Ok(Some(o)) => o,
        Ok(None) => {
            return Err(Box::new(detail_err(
                StatusCode::NOT_FOUND,
                format!("no org '{org}'"),
            )));
        }
        Err(e) => {
            return Err(Box::new(detail_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("db: {e}"),
            )));
        }
    };
    match pg::get_dataset(&client, &org_row.id, ds).await {
        Ok(Some(d)) => Ok(d),
        Ok(None) => Err(Box::new(detail_err(
            StatusCode::NOT_FOUND,
            format!("no dataset '{ds}' in org '{org}'"),
        ))),
        Err(e) => Err(Box::new(detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("db: {e}"),
        ))),
    }
}

/// One dataset's share of an org's usage.
#[derive(Serialize, utoipa::ToSchema)]
struct DatasetUsage {
    name: String,
    /// Connected records: standardized source records at `snapshot`.
    records: i64,
    /// The founder tour's sample (#1787): these records count toward the
    /// org's `records` only past `SAMPLE_RECORDS`, org-wide.
    sample: bool,
    /// The lake snapshot counted; null for a dataset with no lake yet.
    snapshot: Option<i64>,
}

/// `GET /v1/orgs/{org}/usage`: the org's consumption of its allowance.
#[derive(Serialize, utoipa::ToSchema)]
struct OrgUsage {
    /// Always `records`: connected records, summed over every dataset, less
    /// `exempt`.
    unit: &'static str,
    records: i64,
    /// Sample records (#1787) left out of `records`: what the org's sample
    /// datasets hold, up to `SAMPLE_RECORDS`. Zero without a sample.
    exempt: i64,
    /// The org's plan: `free` (#1619), or null for an operator-set
    /// allowance or none.
    plan: Option<String>,
    /// The allowance; null is unlimited.
    allowance: Option<i64>,
    /// `allowance - records`, never negative; null when unlimited.
    remaining: Option<i64>,
    /// True once `records > allowance`: the org is inside its soft buffer.
    /// Deliveries are still accepted until `limit`; this is the moment to
    /// raise the allowance, not a refusal (#1522). The free plan has no
    /// buffer, so there it is never true without `at_limit`.
    over_allowance: bool,
    /// Where new deliveries start to be refused: the allowance plus its
    /// soft buffer (`ALLOWANCE_BUFFER_PERCENT`), or the allowance itself on
    /// the free plan. Null when unlimited.
    limit: Option<i64>,
    /// True once `records >= limit`: new deliveries are refused with 402.
    at_limit: bool,
    datasets: Vec<DatasetUsage>,
}

/// The soft buffer above a record allowance, in percent: deliveries are
/// refused only once the org holds the allowance plus this much. The pricing
/// page promises it ("a 10% soft buffer above its record cap, then we prompt
/// you to upgrade", `frontend/src/lib/pricing/config.ts`'s `SOFT_BUFFER_BP`),
/// and the owner made the page the policy (#1522).
pub const ALLOWANCE_BUFFER_PERCENT: i64 = 10;

/// The record count at which new deliveries are refused: the allowance plus
/// its soft buffer, rounded up so a small allowance still has one record of
/// room. Saturating, so an enormous allowance cannot overflow into a refusal.
#[must_use]
pub fn refusal_limit(allowance: i64) -> i64 {
    let allowance = allowance.max(0);
    let buffer = allowance
        .saturating_mul(ALLOWANCE_BUFFER_PERCENT)
        .saturating_add(99)
        / 100;
    allowance.saturating_add(buffer)
}

/// The free plan (#1619): what a self-serve workspace starts on, as
/// `orgs.plan` spells it. NULL there is no plan — an operator-set allowance,
/// or none.
pub const FREE_PLAN: &str = "free";

/// The free plan's allowance, in connected records ("we will do a data set
/// for up to 200 records for free"). It is held exactly: the free plan has no
/// soft buffer, so an org holding this many has its next delivery refused.
/// The public pricing reference generated by `er-server public-pricing` uses this
/// figure for the pricing page, and a frontend unit test holds them equal.
pub const FREE_PLAN_RECORDS: i64 = 200;

/// The founder tour's bundled sample, in records (#1787): what a sample
/// dataset may hold without it counting against the allowance, ORG-WIDE.
/// Records past it count, however many sample datasets hold them, so the flag
/// is worth one sample at most. It is the row count of
/// `frontend/public/samples/meridian-sample-{person,account}.csv`, and a test
/// reads those files to keep it so.
pub const SAMPLE_RECORDS: i64 = 198;

/// Records that count against the allowance, given what an org's ordinary
/// datasets hold (`regular`) and what its sample datasets hold (`sample`):
/// the ordinary ones in full, the samples only past `SAMPLE_RECORDS`.
#[must_use]
pub fn counted_records(regular: i64, sample: i64) -> i64 {
    regular.saturating_add(sample.saturating_sub(SAMPLE_RECORDS).max(0))
}

/// How many counted records adding `add` (ordinary, sample) to `base` would
/// add: what a delivery into either kind of dataset costs the allowance.
#[must_use]
pub fn counted_increase(base: (i64, i64), add: (i64, i64)) -> i64 {
    let before = counted_records(base.0, base.1);
    let after = counted_records(base.0.saturating_add(add.0), base.1.saturating_add(add.1));
    after.saturating_sub(before).max(0)
}

/// Where a free workspace asks for more. There is no billing, so upgrading is
/// a conversation: the pricing page's `SALES_URL`.
const UPGRADE_CONTACT: &str = "sales@dupezero.com";

/// The record count at which an org's new deliveries are refused, by plan:
/// the allowance itself on the free plan, the allowance plus its soft buffer
/// (`refusal_limit`) on any other.
#[must_use]
pub fn plan_refusal_limit(plan: Option<&str>, allowance: i64) -> i64 {
    if plan == Some(FREE_PLAN) {
        allowance.max(0)
    } else {
        refusal_limit(allowance)
    }
}

/// The 402 `detail` for an org at its limit, in its plan's words: the free
/// plan names itself and how to upgrade; any other allowance names its buffer.
fn allowance_refusal_detail(org: &str, plan: Option<&str>, records: i64, allowance: i64) -> String {
    if plan == Some(FREE_PLAN) {
        format!(
            "Free plan — {allowance} records: org '{org}' holds {records} connected records, \
             all the free plan includes, so new deliveries are refused. Reads, reviews and \
             exports continue. To upgrade, contact {UPGRADE_CONTACT}. See GET /v1/orgs/{org}/usage"
        )
    } else {
        format!(
            "org '{org}' holds {records} connected records: its allowance of {allowance} and the \
             {ALLOWANCE_BUFFER_PERCENT}% buffer above it (to {}) are used, so new deliveries \
             are refused until the allowance is raised. Reads, reviews and exports continue. \
             See GET /v1/orgs/{org}/usage",
            refusal_limit(allowance)
        )
    }
}

/// The 402 `detail` for a delivery that would take its org PAST its limit
/// (#1667): what is held, what deliveries accepted but not yet run will add
/// (#1687), what this one would add, and the plan's limit.
fn delivery_refusal_detail(
    org: &str,
    plan: Option<&str>,
    held: i64,
    pending: i64,
    adding: i64,
    allowance: i64,
) -> String {
    let in_flight = if pending > 0 {
        format!(", deliveries accepted but not yet run will add {pending},")
    } else {
        String::new()
    };
    if plan == Some(FREE_PLAN) {
        format!(
            "Free plan — {allowance} records: org '{org}' holds {held} connected \
             records{in_flight} and this delivery would add {adding} more, past the \
             {allowance} the free plan includes, so it is refused and nothing is queued. \
             Reads, reviews and exports continue. To upgrade, contact {UPGRADE_CONTACT}. \
             See GET /v1/orgs/{org}/usage"
        )
    } else {
        format!(
            "org '{org}' holds {held} connected records{in_flight} and this delivery would \
             add {adding} more, past its allowance of {allowance} and the \
             {ALLOWANCE_BUFFER_PERCENT}% buffer above it (to {}), so it is refused and \
             nothing is queued. Send fewer records, or raise the allowance. Reads, reviews \
             and exports continue. See GET /v1/orgs/{org}/usage",
            refusal_limit(allowance)
        )
    }
}

/// Would `adding` records take an org holding `held` past `limit`? Landing
/// exactly ON the limit is allowed: the free plan holds its 200.
#[must_use]
fn passes_limit(held: i64, adding: i64, limit: i64) -> bool {
    held.saturating_add(adding.max(0)) > limit
}

/// A staged delivery's rows, read as ingest reads them (`er_ingest::landing`:
/// the `csv` crate's defaults, a header row naming the columns) — the upper
/// bound on the records it can add. `None` when the bytes are not such a CSV:
/// the run refuses them with its own reason, and the allowance does not guess.
fn staged_rows(path: &std::path::Path) -> Option<i64> {
    let mut reader = csv::Reader::from_path(path).ok()?;
    reader.headers().ok()?;
    let mut rows: i64 = 0;
    let mut record = csv::StringRecord::new();
    while reader.read_record(&mut record).ok()? {
        rows = rows.saturating_add(1);
    }
    Some(rows)
}

/// A staged delivery's distinct record ids: the values of its source's
/// record-id column, which ingest keys each record by. `None` when the bytes
/// are not such a CSV, or carry no record-id column.
fn staged_record_ids(path: &std::path::Path, record_id_column: &str) -> Option<BTreeSet<String>> {
    let mut reader = csv::Reader::from_path(path).ok()?;
    let at = reader
        .headers()
        .ok()?
        .iter()
        .position(|h| h == record_id_column)?;
    let mut ids = BTreeSet::new();
    let mut record = csv::StringRecord::new();
    while reader.read_record(&mut record).ok()? {
        ids.insert(record.get(at)?.to_owned());
    }
    Some(ids)
}

#[cfg(test)]
mod delivery_count_tests {
    use super::{passes_limit, staged_record_ids, staged_rows};

    fn staged(content: &str) -> tempfile::NamedTempFile {
        use std::io::Write;
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(content.as_bytes()).unwrap();
        file
    }

    #[test]
    fn landing_on_the_limit_is_allowed_and_one_past_it_is_not() {
        assert!(!passes_limit(150, 50, 200));
        assert!(passes_limit(150, 51, 200));
        assert!(!passes_limit(0, 200, 200));
        assert!(passes_limit(0, 201, 200));
        assert!(!passes_limit(i64::MAX, -5, i64::MAX));
    }

    #[test]
    fn a_delivery_is_counted_by_its_distinct_record_ids() {
        let file = staged("crm_id,name\nC1,\"Chen, R\"\nC2,Priya\nC1,again\n");
        assert_eq!(staged_rows(file.path()), Some(3));
        let ids = staged_record_ids(file.path(), "crm_id").unwrap();
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), ["C1", "C2"]);
    }

    #[test]
    fn bytes_that_are_not_the_sources_csv_are_not_counted() {
        let file = staged("name\nChen\n");
        assert_eq!(staged_record_ids(file.path(), "crm_id"), None);
        let ragged = staged("crm_id,name\nC1\n");
        assert_eq!(staged_rows(ragged.path()), None);
        assert_eq!(
            staged_rows(std::path::Path::new("/nonexistent/x.csv")),
            None
        );
    }
}

#[cfg(test)]
mod source_priority_tier_tests {
    use super::{config_changed_blocks, tier_for};

    const YAML: &str = include_str!("../../er-config/tests/fixtures/test.yaml");

    /// #1616: reordering source trust re-elects golden values and nothing
    /// else, so it is a tier-A re-assembly rather than a tier-C retrain; any
    /// other change to `sources` keeps its tier C.
    #[test]
    fn a_source_trust_reorder_is_tier_a_and_a_mapping_change_is_not() {
        let old = er_config::load_config_str(YAML).unwrap();
        let mut reordered = old.clone();
        let names: Vec<String> = reordered.sources.keys().cloned().collect();
        let first = reordered.sources[&names[0]].priority_rank;
        let second = reordered.sources[&names[1]].priority_rank;
        reordered.sources.get_mut(&names[0]).unwrap().priority_rank = second;
        reordered.sources.get_mut(&names[1]).unwrap().priority_rank = first;
        let changed = config_changed_blocks(&old, &reordered);
        assert_eq!(changed, ["sources.priority_rank"]);
        assert_eq!(tier_for(&changed), Some("A"));

        let mut remapped = reordered.clone();
        remapped
            .sources
            .get_mut(&names[0])
            .unwrap()
            .updated_at_column = "modified_on".to_string();
        let changed = config_changed_blocks(&old, &remapped);
        assert_eq!(changed, ["sources"]);
        assert_eq!(tier_for(&changed), Some("C"));
    }
}

#[cfg(test)]
mod allowance_buffer_tests {
    use super::{
        FREE_PLAN, FREE_PLAN_RECORDS, SAMPLE_RECORDS, allowance_refusal_detail, counted_increase,
        counted_records, delivery_refusal_detail, plan_refusal_limit, refusal_limit,
    };

    #[test]
    fn a_sample_is_free_up_to_the_bundled_samples_size_and_no_further() {
        assert_eq!(counted_records(50, 0), 50);
        assert_eq!(counted_records(50, SAMPLE_RECORDS), 50);
        assert_eq!(counted_records(50, SAMPLE_RECORDS + 7), 57);
        // Org-wide, not per sample dataset: two samples share one exemption.
        assert_eq!(counted_records(0, 2 * SAMPLE_RECORDS), SAMPLE_RECORDS);
        assert_eq!(counted_records(i64::MAX, i64::MAX), i64::MAX);
    }

    #[test]
    fn a_delivery_costs_what_it_adds_past_the_exemption() {
        // The tour's own sample, into an empty workspace: nothing counted.
        assert_eq!(counted_increase((0, 0), (0, SAMPLE_RECORDS)), 0);
        // Ten more sample records than the bundle: those ten count.
        assert_eq!(counted_increase((0, 0), (0, SAMPLE_RECORDS + 10)), 10);
        // A sample already full: every further sample record counts.
        assert_eq!(counted_increase((0, SAMPLE_RECORDS), (0, 3)), 3);
        // Part-way: only what passes the bundle counts.
        assert_eq!(counted_increase((0, SAMPLE_RECORDS - 2), (0, 5)), 3);
        // Ordinary records always count, whatever the samples hold.
        assert_eq!(counted_increase((0, SAMPLE_RECORDS), (4, 0)), 4);
        assert_eq!(counted_increase((10, 0), (4, 2)), 4);
    }

    /// `SAMPLE_RECORDS` is the founder tour's bundled sample, read from the
    /// files the browser loads. A bigger sample would otherwise turn its extra
    /// records into charged ones the tour put there; a smaller one would let a
    /// sample dataset hold free records the tour never gave it.
    #[test]
    fn the_exemption_is_the_bundled_samples_size() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../frontend/public/samples");
        for kind in ["person", "account"] {
            let path = dir.join(format!("meridian-sample-{kind}.csv"));
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
            let mut reader = csv::Reader::from_reader(text.as_bytes());
            let mut rows: i64 = 0;
            for record in reader.records() {
                record.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                rows += 1;
            }
            assert_eq!(
                rows,
                SAMPLE_RECORDS,
                "{} has {rows} records",
                path.display()
            );
        }
    }

    #[test]
    fn a_delivery_past_the_free_plan_is_refused_in_the_plans_words() {
        let detail = delivery_refusal_detail("acme", Some(FREE_PLAN), 46, 0, 155, 200);
        assert!(detail.starts_with("Free plan — 200 records: "), "{detail}");
        assert!(detail.contains("holds 46 connected records"), "{detail}");
        assert!(detail.contains("would add 155 more"), "{detail}");
        assert!(detail.contains("nothing is queued"), "{detail}");
        assert!(detail.contains("contact sales@dupezero.com"), "{detail}");
        assert!(!detail.contains("buffer"), "{detail}");
    }

    #[test]
    fn a_delivery_past_an_operator_allowance_names_the_buffer() {
        let detail = delivery_refusal_detail("acme", None, 900, 0, 300, 1_000);
        assert!(detail.contains("would add 300 more"), "{detail}");
        assert!(detail.contains("10% buffer above it (to 1100)"), "{detail}");
        assert!(!detail.contains("Free plan"), "{detail}");
        assert!(!detail.contains("not yet run"), "{detail}");
    }

    #[test]
    fn deliveries_still_in_flight_are_named_in_the_refusal() {
        let detail = delivery_refusal_detail("acme", Some(FREE_PLAN), 0, 150, 60, 200);
        assert!(
            detail.contains(
                "holds 0 connected records, deliveries accepted but not yet run will add 150, \
                 and this delivery would add 60 more"
            ),
            "{detail}"
        );
    }

    #[test]
    fn the_free_plan_refuses_at_its_allowance_with_no_buffer() {
        let free = Some(FREE_PLAN);
        assert_eq!(plan_refusal_limit(free, FREE_PLAN_RECORDS), 200);
        // Holding 199 there is room for one more; holding 200, the next is refused.
        assert!(199 < plan_refusal_limit(free, FREE_PLAN_RECORDS));
        assert!(200 >= plan_refusal_limit(free, FREE_PLAN_RECORDS));
        assert_eq!(plan_refusal_limit(free, -1), 0);
    }

    #[test]
    fn any_other_allowance_keeps_its_buffer() {
        assert_eq!(plan_refusal_limit(None, 200), 220);
        assert_eq!(
            plan_refusal_limit(None, 1_000_000),
            refusal_limit(1_000_000)
        );
    }

    #[test]
    fn the_free_plans_refusal_names_the_plan_and_how_to_upgrade() {
        let detail = allowance_refusal_detail("acme", Some(FREE_PLAN), 200, 200);
        assert!(detail.starts_with("Free plan — 200 records: "), "{detail}");
        assert!(detail.contains("holds 200 connected records"), "{detail}");
        assert!(
            detail.contains("Reads, reviews and exports continue"),
            "{detail}"
        );
        assert!(detail.contains("contact sales@dupezero.com"), "{detail}");
        assert!(!detail.contains("buffer"), "{detail}");
    }

    #[test]
    fn an_operator_allowances_refusal_names_its_buffer() {
        let detail = allowance_refusal_detail("acme", None, 1_100, 1_000);
        assert!(
            detail.contains("allowance of 1000 and the 10% buffer"),
            "{detail}"
        );
        assert!(detail.contains("(to 1100)"), "{detail}");
        assert!(!detail.contains("Free plan"), "{detail}");
    }

    #[test]
    fn refusals_start_ten_percent_above_the_allowance() {
        assert_eq!(refusal_limit(1_000_000), 1_100_000);
        assert_eq!(refusal_limit(250_000), 275_000);
    }

    #[test]
    fn a_small_allowance_still_has_a_record_of_room() {
        // 10% of 5 is half a record; the buffer rounds up, never to nothing.
        assert_eq!(refusal_limit(5), 6);
        assert_eq!(refusal_limit(1), 2);
    }

    #[test]
    fn a_zero_allowance_refuses_at_once_and_nothing_overflows() {
        assert_eq!(refusal_limit(0), 0);
        assert_eq!(refusal_limit(-3), 0);
        assert_eq!(refusal_limit(i64::MAX), i64::MAX);
    }
}

/// Count every dataset's connected records. A dataset whose lake cannot be
/// opened — still provisioning, or not yet attached — counts zero and says so
/// with a null snapshot, rather than failing the whole report. The org's
/// `records` leaves out up to `SAMPLE_RECORDS` of its sample datasets'
/// records (#1787): `counted_records`.
async fn measure_usage(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
) -> Result<OrgUsage, Box<axum::response::Response>> {
    let datasets = pg::list_datasets(client, &org_row.id)
        .await
        .map_err(|e| Box::new(pg_err(e)))?;
    let mut out = Vec::with_capacity(datasets.len());
    for d in datasets {
        let name = d.name.clone();
        let sample = d.sample;
        let account = d.entity_type == "account";
        let counted = with_dataset_lake(d, move |session, _| {
            read::connected_records(session, account)
        })
        .await;
        let (snapshot, records) = match counted {
            Ok(Ok((snapshot, n))) => (Some(snapshot), n),
            Ok(Err(e)) => {
                tracing::warn!(er.dataset = %name, error = %e, "usage: the dataset's records could not be counted");
                (None, 0)
            }
            Err(_) => (None, 0),
        };
        out.push(DatasetUsage {
            name,
            records,
            sample,
            snapshot,
        });
    }
    let (regular, samples) = usage_split(&out);
    let records = counted_records(regular, samples);
    let exempt = regular.saturating_add(samples).saturating_sub(records);
    let allowance = org_row.record_allowance;
    let plan = org_row.plan.as_deref();
    let limit = allowance.map(|a| plan_refusal_limit(plan, a));
    Ok(OrgUsage {
        unit: "records",
        records,
        exempt,
        plan: org_row.plan.clone(),
        allowance,
        remaining: allowance.map(|a| (a - records).max(0)),
        over_allowance: allowance.is_some_and(|a| records > a),
        limit,
        at_limit: limit.is_some_and(|l| records >= l),
        datasets: out,
    })
}

/// What an org's ordinary datasets hold, and what its sample datasets hold.
fn usage_split(datasets: &[DatasetUsage]) -> (i64, i64) {
    datasets
        .iter()
        .fold((0_i64, 0_i64), |(regular, sample), d| {
            if d.sample {
                (regular, sample.saturating_add(d.records))
            } else {
                (regular.saturating_add(d.records), sample)
            }
        })
}

/// The 402 a delivery gets once its org has reached its refusal limit
/// (`plan_refusal_limit`): on the free plan, its allowance; otherwise the
/// allowance and the soft buffer above it, between which deliveries are still
/// accepted and `GET …/usage` reports `over_allowance`.
/// Fails open: a count that cannot be taken never blocks a customer's data.
async fn allowance_refusal(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
) -> Option<axum::response::Response> {
    let allowance = org_row.record_allowance?;
    let Ok(usage) = measure_usage(client, org_row).await else {
        tracing::warn!(er.org = %org_row.name, "usage could not be measured; the delivery is accepted");
        return None;
    };
    usage.at_limit.then(|| {
        detail_err(
            StatusCode::PAYMENT_REQUIRED,
            allowance_refusal_detail(
                &org_row.name,
                org_row.plan.as_deref(),
                usage.records,
                allowance,
            ),
        )
    })
}

/// The 402 for a staged delivery that would take its org PAST its refusal
/// limit (#1667), checked once the delivery's bytes are known and before
/// anything is published or queued: the HTTP face of [`allowance_verdict`],
/// which every delivery path shares.
async fn staged_delivery_refusal(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
    d: &pg::DatasetDetail,
    source: &str,
    spec: &er_config::SourceSpec,
    staged: &str,
) -> Option<axum::response::Response> {
    let detail = allowance_verdict(
        client,
        org_row,
        d,
        source,
        &spec.record_id_column,
        std::path::Path::new(staged),
    )
    .await?;
    Some(detail_err(StatusCode::PAYMENT_REQUIRED, detail))
}

/// Why an org at its refusal limit takes nothing more, before any bytes are
/// fetched: the S3 poller asks this before downloading an object, so a full
/// workspace costs no transfer per poll. `None` when there is room, no
/// allowance, or usage cannot be measured.
pub(crate) async fn at_limit_detail(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
) -> Option<String> {
    let allowance = org_row.record_allowance?;
    let usage = measure_usage(client, org_row).await.ok()?;
    usage.at_limit.then(|| {
        allowance_refusal_detail(
            &org_row.name,
            org_row.plan.as_deref(),
            usage.records,
            allowance,
        )
    })
}

/// A delivery accepted but not yet landed (#1687): its run is queued or
/// running, and the lake may not hold its records yet.
struct PendingDelivery {
    dataset: pg::DatasetDetail,
    source: String,
    record_id_column: String,
    path: std::path::PathBuf,
}

/// Every delivery of the org whose ingest run is queued or running, located
/// on disk with the record-id column its source declares. A delivery that
/// cannot be located — no drop root, no published config, a pin that does not
/// parse — is passed over: the allowance fails open, never shut.
async fn pending_deliveries(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
) -> Vec<PendingDelivery> {
    let rows = match er_entities::job::read::inflight_deliveries(client, &org_row.id).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(er.org = %org_row.name, error = %e, "in-flight deliveries could not be listed; they are not counted");
            return Vec::new();
        }
    };
    let mut datasets: std::collections::HashMap<
        String,
        Option<(pg::DatasetDetail, er_config::Config)>,
    > = std::collections::HashMap::new();
    let mut out = Vec::new();
    for row in rows {
        let Some(dataset_id) = row.dataset_id else {
            continue;
        };
        let Some(pin) = row
            .params
            .get("delivery")
            .and_then(|p| serde_json::from_value::<delivery::DeliveryPin>(p.clone()).ok())
        else {
            continue;
        };
        if !datasets.contains_key(&dataset_id) {
            let resolved = match pg::get_dataset_by_id(client, &dataset_id).await {
                Ok(Some(d)) => dataset_active_config(client, &d).await.ok().map(|c| (d, c)),
                _ => None,
            };
            datasets.insert(dataset_id.clone(), resolved);
        }
        let Some(Some((dataset, config))) = datasets.get(&dataset_id) else {
            continue;
        };
        let (Some(root), Some(spec)) = (
            dataset.drop_root.as_deref(),
            config.sources.get(&pin.source),
        ) else {
            continue;
        };
        let Some(path) = pin.published_csv(std::path::Path::new(root)) else {
            continue;
        };
        out.push(PendingDelivery {
            dataset: dataset.clone(),
            source: pin.source.clone(),
            record_id_column: spec.record_id_column.clone(),
            path,
        });
    }
    out
}

/// How many of `keys` a dataset holds as connected records. A lake that cannot
/// be opened or read holds none of them, as `measure_usage` counts it.
async fn held_keys(d: &pg::DatasetDetail, keys: &BTreeSet<String>) -> i64 {
    if keys.is_empty() {
        return 0;
    }
    let joined = keys.iter().cloned().collect::<Vec<_>>().join("\u{1f}");
    let account = d.entity_type == "account";
    match with_dataset_lake(d.clone(), move |session, _| {
        read::held_record_keys(session, account, &joined)
    })
    .await
    {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => {
            tracing::warn!(er.dataset = %d.name, error = %e, "held records could not be counted; none are assumed held");
            0
        }
        Err(_) => 0,
    }
}

/// A delivery file's record keys (`source:record_id`), read off the async
/// executor. `None` when it is not the source's CSV.
async fn delivered_keys(
    path: std::path::PathBuf,
    source: String,
    record_id_column: String,
) -> Option<BTreeSet<String>> {
    er_obs::spawn_blocking_in_span(move || {
        staged_record_ids(&path, &record_id_column).map(|ids| {
            ids.iter()
                .filter_map(|id| er_ids::record_key(&source, id).ok())
                .collect()
        })
    })
    .await
    .ok()
    .flatten()
}

/// Whether a delivery may land under its org's record allowance — the one
/// check every delivery path shares (#1667, #1687): the JSON push, a file
/// import, an upload's completion, the S3 poller and the Salesforce extract.
/// Returns the refusal's `detail`, or `None` to accept.
///
/// A delivery is judged by what it would ADD: its distinct record keys, less
/// those the dataset already holds, because a re-delivered record is one
/// record. Deliveries accepted but not yet landed count too, the same way and
/// as one set per dataset, so two sent before the first run finishes cannot
/// both fit, while re-sending records still in flight adds nothing. The rule is
/// the same for every plan; only the limit differs (the free plan's is its
/// allowance, any other's the allowance plus its buffer). A delivery is refused
/// whole, never partly accepted, because it is one immutable file consumed by
/// one run.
///
/// A sample dataset's new records (#1787) are free until the org's samples
/// hold `SAMPLE_RECORDS`; past that they count like any other
/// (`counted_increase`).
///
/// Rows bound what the files can add, so the key lookups run only when that
/// bound passes the limit. Fails open — usage that cannot be measured, or a
/// file that is not the source's CSV, never blocks a customer's data; the run
/// reports a malformed file itself.
pub(crate) async fn allowance_verdict(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
    d: &pg::DatasetDetail,
    source: &str,
    record_id_column: &str,
    staged: &std::path::Path,
) -> Option<String> {
    let allowance = org_row.record_allowance?;
    let plan = org_row.plan.as_deref();
    let Ok(usage) = measure_usage(client, org_row).await else {
        tracing::warn!(er.org = %org_row.name, "usage could not be measured; the delivery is accepted");
        return None;
    };
    if usage.at_limit {
        return Some(allowance_refusal_detail(
            &org_row.name,
            plan,
            usage.records,
            allowance,
        ));
    }
    let limit = plan_refusal_limit(plan, allowance);
    let pending = pending_deliveries(client, org_row).await;

    // The bound: every row of this delivery and of those in flight.
    let staged_path = staged.to_path_buf();
    let pending_paths: Vec<std::path::PathBuf> = pending.iter().map(|p| p.path.clone()).collect();
    let rows = er_obs::spawn_blocking_in_span(move || {
        let own = staged_rows(&staged_path)?;
        let in_flight = pending_paths
            .iter()
            .filter_map(|p| staged_rows(p))
            .fold(0_i64, i64::saturating_add);
        Some(own.saturating_add(in_flight))
    })
    .await
    .ok()
    .flatten()?;
    if !passes_limit(usage.records, rows, limit) {
        return None;
    }

    // The count: per dataset, the keys in flight and, for the target, these.
    let own = delivered_keys(
        staged.to_path_buf(),
        source.to_owned(),
        record_id_column.to_owned(),
    )
    .await?;
    let mut by_dataset: std::collections::BTreeMap<String, (pg::DatasetDetail, BTreeSet<String>)> =
        std::collections::BTreeMap::new();
    by_dataset.insert(d.id.clone(), (d.clone(), BTreeSet::new()));
    for p in pending {
        let Some(keys) = delivered_keys(p.path, p.source, p.record_id_column).await else {
            continue;
        };
        by_dataset
            .entry(p.dataset.id.clone())
            .or_insert_with(|| (p.dataset.clone(), BTreeSet::new()))
            .1
            .extend(keys);
    }
    // New keys, split (ordinary, sample): a sample dataset's are free until
    // the org's samples hold `SAMPLE_RECORDS` (#1787).
    let bucket = |acc: &mut (i64, i64), sample: bool, n: i64| {
        if sample {
            acc.1 = acc.1.saturating_add(n);
        } else {
            acc.0 = acc.0.saturating_add(n);
        }
    };
    let mut pending_add = (0_i64, 0_i64);
    let mut with_this_add = (0_i64, 0_i64);
    for (id, (dataset, keys)) in &by_dataset {
        let pending_new = (len_i64(keys) - held_keys(dataset, keys).await).max(0);
        bucket(&mut pending_add, dataset.sample, pending_new);
        if *id == d.id {
            let all: BTreeSet<String> = keys.union(&own).cloned().collect();
            let all_new = (len_i64(&all) - held_keys(dataset, &all).await).max(0);
            bucket(&mut with_this_add, dataset.sample, all_new);
        } else {
            bucket(&mut with_this_add, dataset.sample, pending_new);
        }
    }
    let held = usage_split(&usage.datasets);
    let in_flight = counted_increase(held, pending_add);
    let with_this = counted_increase(held, with_this_add);
    let adding = with_this.saturating_sub(in_flight).max(0);
    passes_limit(usage.records, in_flight.saturating_add(adding), limit).then(|| {
        delivery_refusal_detail(
            &org_row.name,
            plan,
            usage.records,
            in_flight,
            adding,
            allowance,
        )
    })
}

fn len_i64<T>(set: &BTreeSet<T>) -> i64 {
    i64::try_from(set.len()).unwrap_or(i64::MAX)
}

/// The Salesforce extract's allowance check (#1687): its pod published the
/// delivery under the order's drop root, and the control half asks this before
/// queueing the run that would land it. `None` to accept — no allowance, or
/// nothing it needs (the org, the dataset, its published config) can be read.
pub(crate) async fn published_delivery_refusal(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
    pin: &delivery::DeliveryPin,
    drop_root: &std::path::Path,
) -> Option<String> {
    let org_row = pg::get_org_by_id(client, org_id).await.ok()??;
    org_row.record_allowance?;
    let d = pg::get_dataset_by_id(client, dataset_id).await.ok()??;
    let config = dataset_active_config(client, &d).await.ok()?;
    let spec = config.sources.get(&pin.source)?;
    let path = pin.published_csv(drop_root)?;
    allowance_verdict(
        client,
        &org_row,
        &d,
        &pin.source,
        &spec.record_id_column,
        &path,
    )
    .await
}

/// Viewer+: the org's usage against its allowance (`GET /v1/orgs/{org}/usage`).
/// The unit is connected records — standardized source records, summed over
/// every dataset at each one's latest snapshot. A record delivered twice, or
/// re-delivered with changes, is one record; a failed or canceled run lands
/// nothing and adds nothing.
async fn org_usage(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "usage requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    match measure_usage(&client, &org_row).await {
        Ok(usage) => Json(usage).into_response(),
        Err(r) => *r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowanceIn {
    /// Connected records the org may hold; null removes the limit. Setting it
    /// takes the org off the free plan, which is how an operator lifts one.
    record_allowance: Option<i64>,
    /// `free` puts the org on the free plan (#1619): an allowance of 200
    /// connected records with no soft buffer. Send it alone; omit it to set
    /// `record_allowance` instead.
    plan: Option<String>,
}

/// `PATCH /v1/orgs/{org}/allowance`: the allowance now in force.
#[derive(Serialize, utoipa::ToSchema)]
struct AllowanceSet {
    name: String,
    record_allowance: Option<i64>,
    /// `free`, or null for an operator-set allowance (or none).
    plan: Option<String>,
}

/// Operator: set or clear an org's record allowance, or put it on the free
/// plan (`PATCH /v1/orgs/{org}/allowance`) — the pilot entitlement (#518).
/// `{"plan": "free"}` is the free plan's 200 records with no buffer, the call
/// self-serve provisioning makes (#1402); `{"record_allowance": n}` (or null
/// for unlimited) is an operator allowance with its 10% buffer, and takes the
/// org off the free plan.
async fn set_allowance(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<AllowanceIn>,
) -> impl IntoResponse {
    if let Err(e) = operator_only(&principal) {
        return e.into_response();
    }
    if body.record_allowance.is_some_and(|a| a < 0) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "record_allowance must be zero or more, or null for unlimited",
        );
    }
    let (record_allowance, plan) = match body.plan.as_deref() {
        None => (body.record_allowance, None),
        Some(FREE_PLAN) if body.record_allowance.is_none() => {
            (Some(FREE_PLAN_RECORDS), Some(FREE_PLAN))
        }
        Some(FREE_PLAN) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "the free plan's allowance is {FREE_PLAN_RECORDS} records: send plan or \
                     record_allowance, not both"
                ),
            );
        }
        Some(_) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "plan must be 'free', or omitted to set record_allowance",
            );
        }
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "allowances require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::set_record_allowance(&client, &org, record_allowance, plan).await {
        Ok(true) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "org.allowance",
                &json!({ "record_allowance": record_allowance, "plan": plan }),
            )
            .await;
            Json(AllowanceSet {
                name: org,
                record_allowance,
                plan: plan.map(str::to_owned),
            })
            .into_response()
        }
        Ok(false) => detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => pg_err(e),
    }
}

/// `GET`/`PUT /v1/orgs/{org}/ai-settings`: the org's AI switch.
#[derive(Serialize, utoipa::ToSchema)]
struct AiSettingsOut {
    /// Whether any AI path may run for the org, interactive or unattended. Off
    /// outranks every dataset's review policy. When `configured` is false this
    /// is the inherited default.
    enabled: bool,
    /// The model id the org chose; null inherits the deployment's default.
    model: Option<String>,
    /// Whether interactive requests use the org's sealed model key. This
    /// endpoint returns only the setting. Unattended model calls require
    /// deployment credentials and are disabled for an org using its own key.
    own_key: bool,
    /// Whether the org has ever chosen, as opposed to inheriting.
    configured: bool,
    /// Who last changed the settings; null while inherited.
    updated_by: Option<String>,
    /// When the settings last changed (RFC 3339); null while inherited.
    updated_at: Option<String>,
}

impl From<pg::AiSettings> for AiSettingsOut {
    fn from(s: pg::AiSettings) -> Self {
        Self {
            enabled: s.enabled,
            model: s.model,
            own_key: s.own_key,
            configured: s.configured,
            updated_by: s.updated_by,
            updated_at: s.updated_at.map(|at| at.to_rfc3339()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AiSettingsIn {
    /// Whether any AI path may run for the org.
    enabled: bool,
    /// A model id, or null for the deployment's default.
    #[serde(default)]
    model: Option<String>,
    /// Whether interactive calls use the org's sealed model key.
    #[serde(default)]
    own_key: bool,
}

/// `GET /v1/orgs/{org}/ai-usage`'s query.
#[derive(Debug, Clone, Default, Deserialize)]
struct AiUsageQuery {
    /// How far back to sum, in days: 1 to 366, default 30.
    days: Option<String>,
}

/// One purpose's model calls in the window.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct AiUsageRowOut {
    /// What the calls were for: `review_adjudicate`, `source_analysis`,
    /// `survivorship_suggest`.
    purpose: String,
    /// Calls that reached the model, answered or not.
    calls: i64,
    /// Of those, the calls that produced nothing usable.
    abstentions: i64,
    /// Tokens in and out together.
    tokens: i64,
}

/// `GET /v1/orgs/{org}/ai-usage`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct AiUsageOut {
    days: i64,
    /// The window's start (RFC 3339).
    since: String,
    rows: Vec<AiUsageRowOut>,
}

/// Viewer+: the org's model calls er-server made, summed per purpose over the
/// last `days` (`GET /v1/orgs/{org}/ai-usage`, #1696) — every AI review job's,
/// source analysis' and survivorship suggestion's call, an abstention
/// included. Metering, not billing: tokens, not prices.
async fn ai_usage(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Query(query): Query<AiUsageQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let days = match query.days.as_deref().map(str::parse::<i64>) {
        None => 30,
        Some(Ok(d)) if (1..=366).contains(&d) => d,
        Some(_) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "days must be an integer from 1 to 366",
            );
        }
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "AI usage requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let since = chrono::Utc::now() - chrono::Duration::days(days);
    let since_text = since.to_rfc3339();
    match er_entities::ai_usage_record::read::since(&client, &org_row.id, &since_text).await {
        Ok(rows) => Json(AiUsageOut {
            days,
            since: since_text,
            rows: rows
                .into_iter()
                .map(|r| AiUsageRowOut {
                    purpose: r.purpose,
                    calls: r.calls.unwrap_or(0),
                    abstentions: r.abstentions.unwrap_or(0),
                    tokens: r.tokens.unwrap_or(0),
                })
                .collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// The longest model id accepted. No allowlist: a wrong id is a loud failure
/// on the first call, and an allowlist would refuse a newly released model.
const AI_MODEL_MAX_LEN: usize = 200;

/// Viewer+: the org's AI switch (`GET /v1/orgs/{org}/ai-settings`) — the one
/// row every AI path reads (#1613). An org that has never chosen inherits the
/// deployment default, reported with `configured: false`.
async fn get_ai_settings(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "AI settings require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    match pg::ai_settings(&client, &org_row.id).await {
        Ok(settings) => Json(AiSettingsOut::from(settings)).into_response(),
        Err(e) => pg_err(e),
    }
}

/// Admin+: set the org's AI switch (`PUT /v1/orgs/{org}/ai-settings`). The
/// whole choice is replaced; turning AI off stops every AI path for the org,
/// including a dataset whose review policy says `decide`.
async fn set_ai_settings(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<AiSettingsIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let model = body.model.as_deref().map(str::trim);
    if model.is_some_and(|m| m.is_empty() || m.len() > AI_MODEL_MAX_LEN) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("model must be 1 to {AI_MODEL_MAX_LEN} characters, or null for the default"),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "AI settings require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::put_ai_settings(
        &client,
        &org_row.id,
        body.enabled,
        model,
        body.own_key,
        &principal.actor,
    )
    .await
    {
        Ok(settings) => {
            record_ai_setting_change(&client, &org, &org_row.id, &principal.actor, &settings).await;
            Json(AiSettingsOut::from(settings)).into_response()
        }
        Err(e) => pg_err(e),
    }
}

async fn record_ai_setting_change(
    client: &tokio_postgres::Client,
    org: &str,
    org_id: &str,
    actor: &str,
    settings: &pg::AiSettings,
) {
    // Stop queued reviews when AI is disabled. Settlement checks the switch
    // again before applying decisions, including after a failed cancellation.
    let canceled = if settings.enabled {
        0
    } else {
        ai_review::cancel_for_org(client, org_id)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(er.org = %org, error = %e, "canceling the org's AI reviews failed");
                0
            })
    };
    let _ = pg::audit(
        client,
        actor,
        Some(org),
        None,
        "org.ai_settings",
        &json!({
            "enabled": settings.enabled,
            "model": settings.model,
            "own_key": settings.own_key,
            "canceled_ai_reviews": canceled,
        }),
    )
    .await;
}

/// Run the complete lake session lifecycle off the async executor. Only owned
/// results cross back; opening, querying and dropping a session all happen in
/// the bounded blocking closure. Authorization and dataset lookup precede this.
/// Connected records per (org id, dataset id), counted in each active
/// dataset's lake — the denominator of the cost roll-up's disproportion and
/// cost-per-million scalars (#667). A lake that cannot be opened counts as
/// unknown (absent), never zero.
///
/// # Errors
/// Listing orgs or datasets failing.
pub async fn lake_record_counts(
    client: &tokio_postgres::Client,
) -> Result<std::collections::BTreeMap<(String, String), i64>, tokio_postgres::Error> {
    let mut out = std::collections::BTreeMap::new();
    for org in pg::list_orgs(client).await? {
        if org.state != "active" {
            continue;
        }
        for d in pg::list_datasets(client, &org.id).await? {
            if d.state != "active" {
                continue;
            }
            let key = (org.id.clone(), d.id.clone());
            let account = d.entity_type == "account";
            if let Ok(Ok((_, n))) = with_dataset_lake(d, move |session, _| {
                read::connected_records(session, account)
            })
            .await
            {
                out.insert(key, n);
            }
        }
    }
    Ok(out)
}

/// `er-server cost-roll`: attribute the current and previous period's runner
/// cost from the CUR, store it, and emit the alarm scalars (#667).
///
/// # Errors
/// Any step failing, as text; the CronJob's failure is the signal.
pub async fn cost_roll_main() -> Result<cost_roll::RollReport, String> {
    let dsn = std::env::var("ER_PG_DSN").map_err(|_| "ER_PG_DSN is not set".to_string())?;
    let mut client = pg::connect(&dsn)
        .await
        .map_err(|e| format!("connecting: {}", errfmt::chain(&e)))?;
    pg::ensure_schema(&mut client)
        .await
        .map_err(|e| format!("schema: {}", errfmt::chain(&e)))?;
    let records = lake_record_counts(&client)
        .await
        .map_err(|e| format!("counting records: {e}"))?;
    let cur = cost_aws::Athena::from_env().await;
    let sink = cost_aws::CloudWatch::from_env().await;
    let statements = LakeStatementTimes::load(&client)
        .await
        .map_err(|e| format!("listing datasets: {e}"))?;
    cost_roll::roll(
        &client,
        &cur,
        &records,
        &sink,
        &statements,
        chrono::Utc::now(),
    )
    .await
}

/// Statement times from each active dataset's own lake (#1330): the
/// `statement_executions` rows its runs' lake-writing pod tasks recorded.
struct LakeStatementTimes {
    datasets: std::collections::BTreeMap<(String, String), pg::DatasetDetail>,
}

impl LakeStatementTimes {
    async fn load(client: &tokio_postgres::Client) -> Result<Self, tokio_postgres::Error> {
        let mut datasets = std::collections::BTreeMap::new();
        for org in pg::list_orgs(client).await? {
            if org.state != "active" {
                continue;
            }
            for d in pg::list_datasets(client, &org.id).await? {
                if d.state == "active" {
                    datasets.insert((org.id.clone(), d.id.clone()), d);
                }
            }
        }
        Ok(Self { datasets })
    }
}

impl cost_roll::StatementSource for LakeStatementTimes {
    async fn durations(
        &self,
        org_id: &str,
        dataset_id: &str,
        run_ids: &[String],
    ) -> Result<Vec<cost_roll::StatementTime>, String> {
        let Some(d) = self
            .datasets
            .get(&(org_id.to_string(), dataset_id.to_string()))
            .cloned()
        else {
            return Err(format!("dataset {dataset_id} is not active"));
        };
        let ids = run_ids.join("\u{1f}");
        let read = with_dataset_lake(d, move |session, _| {
            if !session
                .lake_table_exists("statement_executions")
                .map_err(|e| e.to_string())?
            {
                return Ok(Vec::new());
            }
            let snapshot = read::latest_snapshot(session)?;
            er_entities::statement_execution::read::durations_for_runs(
                session.connection(),
                snapshot,
                &ids,
            )
            .map_err(|e| e.to_string())
        })
        .await
        .map_err(|_| "lake unavailable".to_string())?;
        Ok(read?
            .into_iter()
            .map(|r| cost_roll::StatementTime {
                run_id: r.run_id,
                stage: r.stage,
                statement: r.statement,
                total_ms: r.total_ms.unwrap_or(0),
                executions: r.executions.unwrap_or(0),
            })
            .collect())
    }
}

async fn with_dataset_lake<F, T>(
    dataset: pg::DatasetDetail,
    read: F,
) -> Result<T, Box<axum::response::Response>>
where
    F: FnOnce(&dedupe_core::Session, &pg::DatasetDetail) -> T + Send + 'static,
    T: Send + 'static,
{
    lake_reads::run(move || {
        // The catalog-role password merged in memory (#1815).
        let session = read::open_org_lake(&dataset.lake_env()).map_err(|error| {
            Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake unavailable: {error}"),
            ))
        })?;
        Ok(read(&session, &dataset))
    })
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "lake read worker failed");
        Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "lake read failed",
        ))
    })?
}

/// The org's entity type, from its `ER_CONFIG_PATH` yaml. Person when the key is
/// absent, the file is unreadable, or the config omits `entity_type` — so person
/// orgs read exactly as before.
pub(crate) fn entity_type_from_env(env: &Value) -> er_config::EntityType {
    env.get("ER_CONFIG_PATH")
        .and_then(Value::as_str)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| load_config_str(&t).ok())
        .map(|c| c.entity_type)
        .unwrap_or_default()
}

/// The org's auto-merge probability threshold, from its `ER_CONFIG_PATH` yaml.
/// `None` when the key is absent or the file/config is unreadable — the run
/// ledger then omits the per-run auto-merge count rather than report it against a
/// guessed threshold (Thresholds has no Default to fall back to).
fn auto_merge_from_env(env: &Value) -> Option<f64> {
    env.get("ER_CONFIG_PATH")
        .and_then(Value::as_str)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| load_config_str(&t).ok())
        .map(|c| c.thresholds.auto_merge)
}

/// The query parameters of `golden_records_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct GoldenRecordsListQuery {
    /// The opaque `next_cursor` of the previous page; omit for the first page.
    cursor: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Free-text search over the golden record.
    q: Option<String>,
    /// Read at this lake snapshot rather than the latest — a run's
    /// `snapshot`, to read that run's results after a newer run (#1229). An
    /// expired snapshot is a 410, never a read of a different one.
    snapshot: Option<i64>,
}

/// Viewer+: a keyset page of the org's golden (resolved) records
/// (`GET /v1/orgs/{org}/datasets/{ds}/golden-records`). Query: `q` (contains-search), `cursor`
/// (opaque), `limit` (<=200). Reads the org's DuckLake at a pinned snapshot.
async fn golden_records_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<GoldenRecordsListQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    // Keep the actual response constructor in the handler: the OpenAPI source
    // extractor classifies GET media types here. SQL and encoding still run in
    // the bounded blocking closure, with only the finished response crossing out.
    let respond = |result: Result<(i64, read::GoldenArrowPage), Box<axum::response::Response>>| {
        let (snapshot, page) = match result {
            Ok(page) => page,
            Err(response) => return *response,
        };
        // Serialise the page as an Arrow IPC stream (schema message then batches); the
        // snapshot and the next cursor travel in response headers.
        let mut buf: Vec<u8> = Vec::new();
        match arrow::ipc::writer::StreamWriter::try_new(&mut buf, &page.schema) {
            Ok(mut writer) => {
                for batch in &page.batches {
                    if let Err(e) = writer.write(batch) {
                        return detail_err(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("arrow: {e}"),
                        );
                    }
                }
                if let Err(e) = writer.finish() {
                    return detail_err(StatusCode::INTERNAL_SERVER_ERROR, format!("arrow: {e}"));
                }
            }
            Err(e) => return detail_err(StatusCode::INTERNAL_SERVER_ERROR, format!("arrow: {e}")),
        }

        let mut response = axum::response::Response::new(axum::body::Body::from(buf));
        let headers = response.headers_mut();
        headers.insert(
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/vnd.apache.arrow.stream"),
        );
        if let Ok(v) = axum::http::HeaderValue::from_str(&snapshot.to_string()) {
            headers.insert("x-er-snapshot", v);
        }
        if let Some(cursor) = &page.next_cursor
            && let Ok(v) = axum::http::HeaderValue::from_str(cursor)
        {
            headers.insert("x-er-next-cursor", v);
        }
        response
    };
    if let Some(config) = state.duckfleet_reads {
        let config = match config {
            Ok(config) => config,
            Err(error) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, error),
        };
        return lake_reads::run(move || {
            let mut session = match config.open(&dataset.org_id, &dataset.id) {
                Ok(session) => session,
                Err(error) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, error),
            };
            let start = pinned_page_start(
                duckfleet_reads::page_start(&session, params.cursor.as_deref()),
                params.snapshot,
                || duckfleet_reads::snapshot_bounds(&session),
            );
            let page = golden_records_page(&session, &dataset, &params, start);
            if let Err(error) = session.close() {
                tracing::error!(error = %error, "remote lake read cleanup failed");
                return detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "lake session cleanup failed",
                );
            }
            respond(page)
        })
        .await
        .unwrap_or_else(|_| detail_err(StatusCode::SERVICE_UNAVAILABLE, "lake read failed"));
    }
    with_dataset_lake(dataset, move |session, dataset| {
        let start = pinned_page_start(
            read::page_start(session, params.cursor.as_deref()),
            params.snapshot,
            || session.snapshot_bounds().map_err(|e| e.to_string()),
        );
        respond(golden_records_page(
            session.connection(),
            dataset,
            &params,
            start,
        ))
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// A list read's page start with its explicit `snapshot` applied (#1229), or
/// the response refusing it. `bounds` is `(oldest, latest)` retained, read only
/// for a cursor-less request that names a snapshot.
fn pinned_page_start(
    start: Result<(i64, Option<String>), read::PageStartError>,
    requested: Option<i64>,
    bounds: impl FnOnce() -> Result<(i64, i64), String>,
) -> Result<(i64, Option<String>), Box<axum::response::Response>> {
    let start = match start {
        Ok(start) => start,
        Err(read::PageStartError::BadCursor) => {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid cursor",
            )));
        }
        Err(read::PageStartError::Lake(e)) => {
            return Err(Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake: {e}"),
            )));
        }
    };
    read::pin_requested(start, requested, bounds).map_err(|e| {
        Box::new(match e {
            read::PinError::CursorDisagrees { cursor, requested } => detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("the cursor reads snapshot {cursor}; snapshot={requested} contradicts it"),
            ),
            read::PinError::NotYet { requested, latest } => detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("snapshot {requested} does not exist; the latest is {latest}"),
            ),
            read::PinError::Expired { requested, oldest } => detail_err(
                StatusCode::GONE,
                format!("snapshot {requested} has expired; the oldest retained is {oldest}"),
            ),
            read::PinError::Lake(e) => {
                detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}"))
            }
        })
    })
}

fn golden_records_page<E: er_entities::execution::Executor>(
    executor: &E,
    dataset: &pg::DatasetDetail,
    params: &GoldenRecordsListQuery,
    page_start: Result<(i64, Option<String>), Box<axum::response::Response>>,
) -> Result<(i64, read::GoldenArrowPage), Box<axum::response::Response>> {
    let entity_type = match dataset.entity_type.as_str() {
        "account" => er_config::EntityType::Account,
        _ => er_config::EntityType::Person,
    };
    let (snapshot, after) = page_start?;
    let limit = read::parse_limit(params.limit.as_deref());
    let page = match read::golden_arrow_page_with_executor(
        executor,
        entity_type,
        snapshot,
        params.q.as_deref(),
        after.as_deref(),
        limit,
    ) {
        Ok(p) => p,
        Err(e) => {
            return Err(Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake read: {e}"),
            )));
        }
    };

    Ok((snapshot, page))
}

/// The optional point in history a golden read is taken at (O12c).
///
/// Absent means the latest snapshot, which is what every caller wanted before
/// field-value rollback existed. A pinned one is how the UI shows what a field
/// USED to be: DuckLake keeps the old versions, so the history needs no new
/// table — only the ability to ask for a version other than the newest.
#[derive(Debug, serde::Deserialize)]
struct SnapshotQuery {
    snapshot: Option<i64>,
}

/// Viewer+: one resolved entity with members/lineage/events
/// (`GET /v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}`), 404 if absent.
///
/// `?snapshot=N` reads the entity AS IT WAS at lake version N. Out-of-range
/// versions are refused by the lake itself rather than clamped: silently
/// serving the newest data for a pinned historical read would show a reader
/// today's value under yesterday's heading.
async fn golden_record_detail(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    Query(query): Query<SnapshotQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, dataset| {
        let entity_type = match dataset.entity_type.as_str() {
            "account" => er_config::EntityType::Account,
            _ => er_config::EntityType::Person,
        };
        let snapshot = match query.snapshot {
            Some(pinned) => pinned,
            None => match read::latest_snapshot(session) {
                Ok(s) => s,
                Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
            },
        };
        match read::entity_detail(session, entity_type, snapshot, &entity_id) {
            Ok(Some(detail)) => Json(read::GoldenDetail::from(detail)).into_response(),
            Ok(None) => detail_err(StatusCode::NOT_FOUND, format!("no entity '{entity_id}'")),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// Viewer+: dashboard counters over the org's lake (`GET /v1/orgs/{org}/datasets/{ds}/metrics`).
async fn org_metrics(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        let account = dataset.entity_type == "account";
        match read::metrics(session, snapshot, account) {
            Ok(m) => Json::<read::Metrics>(m).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// Viewer+: the shape of the resolved corpus
/// (`GET /v1/orgs/{org}/datasets/{ds}/distributions?snapshot=N`, #1523): every
/// stored pair's score in a hundred 0.01-wide buckets, and how many entities hold
/// each number of records. Read at the latest snapshot, or at a run's
/// `snapshot` to see that run's results after a newer one.
///
/// The full histogram, where the config studio's was drawn from a 200-pair
/// sample: a threshold is a cut through this distribution, so the sample
/// could not say how many pairs a move of 0.01 would carry across.
async fn distributions(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(query): Query<SnapshotQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match query.snapshot {
            Some(pinned) => pinned,
            None => match read::latest_snapshot(session) {
                Ok(s) => s,
                Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
            },
        };
        match read::distributions(session, snapshot) {
            Ok(d) => Json::<read::Distributions>(d).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The query parameters of `org_data_quality`.
#[derive(Debug, Clone, Default, Deserialize)]
struct OrgDataQualityQuery {
    /// A record not updated in this many days counts as stale; an integer.
    stale_days: Option<String>,
}

/// Viewer+: data-quality scores over the org's lake
/// (`GET /v1/orgs/{org}/datasets/{ds}/data-quality?stale_days=N`). Read-only analytics;
/// `stale_days` (default 365) is a presentation parameter, never config.
async fn org_data_quality(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<OrgDataQualityQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let stale_days = params
        .stale_days
        .as_ref()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(365)
        .clamp(1, 36_500);
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        let account = dataset.entity_type == "account";
        match read::data_quality(session, snapshot, stale_days, account) {
            Ok(m) => Json::<read::DataQuality>(m).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The query parameters of `duplicates_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct DuplicatesListQuery {
    /// The opaque `next_cursor` of the previous page; omit for the first page.
    cursor: Option<String>,
    /// Read at this lake snapshot rather than the latest — a run's
    /// `snapshot`, to read that run's results after a newer run (#1229). An
    /// expired snapshot is a 410, never a read of a different one.
    snapshot: Option<i64>,
    /// Exclude groups carrying this tag.
    exclude_tag: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Only groups matched by this model version.
    matched_by: Option<String>,
    /// Only groups whose evidence names this comparison column.
    matched_on: Option<String>,
    /// Upper bound on group confidence (0–100); an integer.
    max_confidence: Option<String>,
    /// Upper bound on group size; an integer.
    max_members: Option<String>,
    /// Jump to the group containing this record key.
    member: Option<String>,
    /// Lower bound on group confidence (0–100); an integer.
    min_confidence: Option<String>,
    /// Lower bound on group size; an integer.
    min_members: Option<String>,
    /// Only groups carrying this tag.
    tag: Option<String>,
    /// `true` or `false`: only (un)verified groups.
    verified: Option<String>,
}

/// Viewer+: duplicate groups (entities with >=2 members)
/// (`GET /v1/orgs/{org}/datasets/{ds}/duplicates`). Keyset page; query `cursor`,
/// `limit`, and the filter bar's parameters: `member` (a record key whose group
/// is returned), `min_members`/`max_members`, `min_confidence`/`max_confidence`
/// (0–100 display scale), `matched_by` (model version), `matched_on`
/// (comparison column), `verified` (true/false), `tag`/`exclude_tag`.
async fn duplicates_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<DuplicatesListQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    let limit = read::parse_limit(params.limit.as_deref());
    let number = |v: Option<&String>| v.and_then(|v| v.trim().parse::<i64>().ok());
    let text = |v: Option<&String>| {
        v.map(String::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let mut filters = read::DuplicateFilters {
        // The clusters an over-merge hides in are the LARGE ones, and a page
        // ordered by entity id will not surface them on its own.
        min_members: number(params.min_members.as_ref()),
        max_members: number(params.max_members.as_ref()),
        min_confidence: number(params.min_confidence.as_ref()),
        max_confidence: number(params.max_confidence.as_ref()),
        model_version: text(params.matched_by.as_ref()),
        matched_on: text(params.matched_on.as_ref()),
        verified: params.verified.as_ref().and_then(|v| match v.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }),
        ..read::DuplicateFilters::default()
    };
    // An inverted band matches nothing, and "nothing" looks like an empty
    // dataset — name the typo instead (the reviews handler does the same for
    // its probability band).
    if let (Some(lo), Some(hi)) = (filters.min_members, filters.max_members)
        && lo > hi
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("min_members {lo} is above max_members {hi}; the band is empty"),
        );
    }
    if let (Some(lo), Some(hi)) = (filters.min_confidence, filters.max_confidence)
        && lo > hi
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("min_confidence {lo} is above max_confidence {hi}; the band is empty"),
        );
    }
    // Tag include/exclude: the taggings live in the control-plane Postgres,
    // so these are the one filter dimension that leaves the lake. Resolved
    // to entity-id sets here; the read filters by membership.
    let (tag, exclude_tag) = (text(params.tag.as_ref()), text(params.exclude_tag.as_ref()));
    if tag.is_some() || exclude_tag.is_some() {
        let Some(dsn) = &state.dsn else {
            return detail_err(StatusCode::NOT_IMPLEMENTED, "tags require Postgres");
        };
        let client = match connect_pg(dsn).await {
            Ok(c) => c,
            Err(r) => return *r,
        };
        let org_row = match org_or_404(&client, &org).await {
            Ok(r) => r,
            Err(r) => return *r,
        };
        let dataset = match dataset_or_404(&client, &org_row, &ds).await {
            Ok(d) => d,
            Err(r) => return *r,
        };
        for (name, slot) in [
            (&tag, &mut filters.tagged),
            (&exclude_tag, &mut filters.excluded),
        ] {
            let Some(name) = name else { continue };
            let ids = match pg::tag_by_name(&client, &org_row.id, name).await {
                // An unknown tag names nothing: an include matches no group,
                // an exclude forbids none — both honest answers.
                Ok(None) => std::collections::HashSet::new(),
                Ok(Some(tag)) => {
                    // One past the cap, so "at the cap" and "truncated at the
                    // cap" are distinguishable — silent truncation would make
                    // an over-broad tag quietly filter by only its first
                    // 10,000 subjects.
                    match pg::subjects_for_tag(
                        &client,
                        &dataset.id,
                        &tag.id,
                        Some("entity"),
                        10_001,
                    )
                    .await
                    {
                        Ok(rows) if rows.len() > 10_000 => {
                            return detail_err(
                                StatusCode::UNPROCESSABLE_ENTITY,
                                format!(
                                    "tag {name:?} marks more than 10,000 entities — too broad to filter by"
                                ),
                            );
                        }
                        Ok(rows) => rows.into_iter().map(|t| t.subject_id).collect(),
                        Err(e) => return pg_err(e),
                    }
                }
                Err(e) => return pg_err(e),
            };
            *slot = Some(ids);
        }
    }
    let member = text(params.member.as_ref());
    with_dataset_lake(dataset, move |session, dataset| {
        let entity_type = match dataset.entity_type.as_str() {
            "account" => er_config::EntityType::Account,
            _ => er_config::EntityType::Person,
        };
        let (snapshot, after) = match pinned_page_start(
            read::page_start(session, params.cursor.as_deref()),
            params.snapshot,
            || session.snapshot_bounds().map_err(|e| e.to_string()),
        ) {
            Ok(x) => x,
            Err(response) => return *response,
        };
        // The member-record search: resolve the key to its entity and pin the
        // list to it, so the group payload is assembled identically on both
        // paths. An unknown key is an empty result, not an error.
        if let Some(member) = member {
            match read::entity_of_record_key(session, snapshot, &member) {
                Ok(Some(entity)) => filters.only_entity = Some(entity),
                Ok(None) => {
                    return match entity_type {
                        er_config::EntityType::Person => Json(PersonDuplicatesPage {
                            items: Vec::new(),
                            snapshot,
                            next_cursor: None,
                        })
                        .into_response(),
                        er_config::EntityType::Account => Json(AccountDuplicatesPage {
                            items: Vec::new(),
                            snapshot,
                            next_cursor: None,
                        })
                        .into_response(),
                    };
                }
                Err(e) => {
                    return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}"));
                }
            }
        }
        match read::duplicates(
            session,
            entity_type,
            snapshot,
            after.as_deref(),
            &filters,
            limit,
        ) {
            Ok((read::DuplicateGroups::Person(items), next_cursor)) => Json(PersonDuplicatesPage {
                items,
                snapshot,
                next_cursor,
            })
            .into_response(),
            Ok((read::DuplicateGroups::Account(items), next_cursor)) => {
                Json(AccountDuplicatesPage {
                    items,
                    snapshot,
                    next_cursor,
                })
                .into_response()
            }
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// A page of active pairwise match scores, at a pinned snapshot.
#[derive(Serialize, utoipa::ToSchema)]
struct MatchScoresPage {
    items: Vec<read::ScoredPair>,
    /// The lake snapshot every page of this walk reads; the cursor pins it.
    snapshot: i64,
    /// Pass as `cursor` for the next page; null on the last page.
    next_cursor: Option<String>,
}

/// A page of a person dataset's duplicate groups, at a pinned snapshot.
#[derive(Serialize, utoipa::ToSchema)]
struct PersonDuplicatesPage {
    items: Vec<read::PersonDuplicateGroup>,
    /// The lake snapshot every page of this walk reads; the cursor pins it.
    snapshot: i64,
    /// Pass as `cursor` for the next page; null on the last page.
    next_cursor: Option<String>,
}

/// A page of an account dataset's duplicate groups, at a pinned snapshot.
#[derive(Serialize, utoipa::ToSchema)]
struct AccountDuplicatesPage {
    items: Vec<read::AccountDuplicateGroup>,
    /// The lake snapshot every page of this walk reads; the cursor pins it.
    snapshot: i64,
    /// Pass as `cursor` for the next page; null on the last page.
    next_cursor: Option<String>,
}

/// `GET …/insights`: the retained metric series, newest first.
#[derive(Serialize, utoipa::ToSchema)]
struct InsightSeries {
    snapshot: i64,
    series: Vec<read::InsightPoint>,
}

/// `GET …/insights/sources`: each source's share of one run's duplication.
#[derive(Serialize, utoipa::ToSchema)]
struct SourceInsights {
    snapshot: i64,
    /// The run reported on; null (with no sources) before any run retained one.
    run_id: Option<String>,
    sources: Vec<read::SourceInsight>,
}

/// The query parameters of `insight_sources`.
#[derive(Debug, Clone, Default, Deserialize)]
struct InsightSourcesQuery {
    /// The run to report on; the newest when omitted.
    run_id: Option<String>,
}

/// Viewer+: one run's per-source duplicate attribution
/// (`GET /v1/orgs/{org}/datasets/{ds}/insights/sources`). Query `run_id`; defaults to the
/// newest snapshot's run.
///
/// The corpus-wide rate says a tenant has a problem; this says which feed it
/// came from, which is the difference between knowing and being able to act.
async fn insight_sources(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<InsightSourcesQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        // Default to the newest run rather than making the caller know one:
        // "which source is causing this" is a question asked about now.
        let run_id = match params.run_id.as_deref() {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => match read::insights(session, snapshot, 1) {
                Ok(series) => match series.into_iter().next() {
                    Some(newest) => newest.run_id,
                    None => {
                        return Json(SourceInsights {
                            snapshot,
                            run_id: None,
                            sources: Vec::new(),
                        })
                        .into_response();
                    }
                },
                Err(e) => {
                    return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}"));
                }
            },
        };
        match read::insight_sources(session, snapshot, &run_id) {
            Ok(sources) => Json(SourceInsights {
                snapshot,
                run_id: Some(run_id),
                sources,
            })
            .into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The query parameters of `insights`.
#[derive(Debug, Clone, Default, Deserialize)]
struct InsightsQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
}

/// Viewer+: the resolution metrics over time (`GET /v1/orgs/{org}/datasets/{ds}/insights`).
///
/// Every dashboard number has always been computed live, so it could say what
/// is true now and nothing about the direction of travel — and "is the
/// duplicate rate going up" is the question an operator actually has. Nothing
/// was retained to answer it until runs started leaving a snapshot behind.
///
/// Newest first, `?limit=` to widen the window.
async fn insights(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<InsightsQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match read::page_start(session, None) {
            Ok((snap, _)) => snap,
            Err(read::PageStartError::BadCursor) => {
                return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "invalid cursor");
            }
            Err(read::PageStartError::Lake(e)) => {
                return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}"));
            }
        };
        let limit = read::parse_limit(params.limit.as_deref());
        match read::insights(session, snapshot, limit) {
            Ok(series) => Json(InsightSeries { snapshot, series }).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The query parameters of `quality`.
#[derive(Debug, Clone, Default, Deserialize)]
struct QualityQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
}

/// Viewer+: the corpus's data-quality picture (`GET /v1/orgs/{org}/datasets/{ds}/quality`).
///
/// The distribution in buckets, the per-dimension means, and the worst records
/// as a work queue. `?limit=` sizes the queue.
///
/// A tenant with no `data_quality` block reads as `configured: false` rather
/// than erroring — scoring is opt-in, and asking about it is a fair question
/// whether or not it is switched on.
async fn quality(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<QualityQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match read::page_start(session, None) {
            Ok((snap, _)) => snap,
            Err(read::PageStartError::BadCursor) => {
                return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "invalid cursor");
            }
            Err(read::PageStartError::Lake(e)) => {
                return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}"));
            }
        };
        let limit = read::parse_limit(params.limit.as_deref());
        match read::quality(session, snapshot, limit) {
            Ok(body) => Json::<read::Quality>(body).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The query parameters of `dataset_profile`.
#[derive(Debug, Clone, Default, Deserialize)]
struct DatasetProfileQuery {
    /// The source system.
    source: Option<String>,
    /// The corpus stage profiled.
    subject: Option<String>,
    /// Profile tier, 1 or 2; an integer (default 1).
    tier: Option<String>,
}

/// Viewer+: a corpus stage's profile
/// (`GET /v1/orgs/{org}/datasets/{ds}/profile`). Query: `subject`
/// (`raw|standardized|golden`, default standardized), `source` (required for
/// `raw`), `tier` (default 1).
///
/// Read-only and viewer-level for the same reason the pre-merge report is:
/// describing a corpus writes nothing. The caveat is the five fields that echo
/// values as stored rather than describing them — `top_values`, `lex_min`,
/// `lex_max`, `num_min`, `num_max` — which are gated to steward+. A viewer gets
/// every statistic with those nulled, and `top_values` keeps its counts and
/// shares, which is what a skew finding actually needs.
///
/// Steward is the bar because a steward can already read the records
/// themselves. It is not a bar a viewer can route around: `GET …/records` takes
/// explicit keys (capped at 50) and will not enumerate, so a column's most
/// frequent values are not otherwise reachable by someone who cannot already
/// name the rows they want.
///
/// A corpus nobody has profiled answers `{"profiled": false}` rather than 404:
/// the dataset exists and the question is fair, the answer is just "not yet".
async fn dataset_profile(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<DatasetProfileQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let subject = params
        .subject
        .as_ref()
        .map_or("standardized", String::as_str)
        .to_string();
    let request = match crate::profile_params::ProfileRequest::from_params(&json!({
        "subject": subject,
        "source": params.source.as_ref(),
        "tier": params.tier.as_ref().and_then(|t| t.parse::<i64>().ok()).unwrap_or(1),
    })) {
        Ok(r) => r,
        // The same parser the writer uses, so a subject this endpoint accepts
        // is one a job could actually run.
        Err(message) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
    };
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match read::page_start(session, None) {
            Ok((snap, _)) => snap,
            Err(read::PageStartError::BadCursor) => {
                return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "invalid cursor");
            }
            Err(read::PageStartError::Lake(e)) => {
                return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}"));
            }
        };
        let source_system = request
            .source
            .clone()
            .unwrap_or_else(|| er_cli::profile::NO_SOURCE.to_string());
        let include_values = guard(&principal, &org, Role::Steward).is_ok();
        match read::profile(
            session,
            snapshot,
            request.subject.as_str(),
            &source_system,
            request.tier,
            include_values,
        ) {
            Ok(body) => Json::<read::Profile>(body).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// Steward+: profile a corpus stage
/// (`POST /v1/orgs/{org}/datasets/{ds}/profile`). Body: the same `subject`,
/// `source`, `tier`, `exact_distinct`, `sample` and `sample_seed` a `profile`
/// job takes. Returns 202 and the job id.
///
/// Steward rather than viewer because this one WRITES — a profile is persisted
/// so it can be compared against the next one — and it takes the dataset's
/// writer slot like any other job.
///
/// The params are validated HERE, through the same parser the dispatcher uses,
/// so a bad request is a 422 naming the problem rather than a job that sits in
/// the queue and then fails. That is the rule the segment resolution in
/// `create_job` already follows.
async fn dataset_profile_run(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if let Err(message) = crate::profile_params::ProfileRequest::from_params(&body) {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message);
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "profiling requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(e) = refuse_unless_active_dataset(&org_row, &d, "profiling") {
        return *e;
    }
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "profile",
        0,
        None,
        Some(&body),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(json!({ "job": { "id": job.id, "kind": job.kind, "state": job.state } })),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// `POST …/exports`'s body: what to export, and optionally at which snapshot.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct ExportIn {
    /// `golden` (one row per golden record), `duplicates` (one row per
    /// duplicate group) or `lineage` (one row per source record: its
    /// `source_system`, `source_record_id` and the `entity_id` it resolved to).
    /// Join `lineage` to `golden` on `entity_id = id` to map every golden
    /// record back to the keys in your own systems, at the same snapshot.
    kind: String,
    /// `csv`, `jsonl` or `parquet` (Snappy-compressed: golden and lineage
    /// with the CSV's columns, duplicates one row per group with its members
    /// as a nested list). Duplicates do not export as `csv`.
    format: String,
    /// The lake snapshot to export: a run's `snapshot`, to export that run's
    /// results. Omitted, the latest is pinned and returned.
    #[serde(default)]
    snapshot: Option<i64>,
}

/// An export accepted: its id, and the snapshot it will read.
#[derive(Serialize, utoipa::ToSchema)]
struct ExportQueued {
    export_id: String,
    snapshot: i64,
    state: String,
}

/// One export's status (`GET …/exports/{export_id}`).
#[derive(Serialize, utoipa::ToSchema)]
struct ExportStatus {
    export_id: String,
    /// The job's state: `queued`, `running`, `succeeded`, `failed`, `canceled`.
    state: String,
    kind: String,
    format: String,
    /// The lake snapshot the export reads; every row in the artifact is as of it.
    snapshot: Option<i64>,
    /// Rows written, once the export has succeeded.
    rows: Option<i64>,
    /// Why it failed: `precondition` (for example the row ceiling) or an
    /// engine class.
    error_class: Option<String>,
    #[schema(value_type = String)]
    created_at: chrono::DateTime<chrono::Utc>,
    #[schema(value_type = Option<String>)]
    finished_at: Option<chrono::DateTime<chrono::Utc>>,
    /// When the artifact stops being downloadable: seven days after it finished.
    #[schema(value_type = Option<String>)]
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Steward+: export the dataset's golden records or duplicate groups at one
/// pinned snapshot, as one CSV or JSON Lines artifact
/// (`POST /v1/orgs/{org}/datasets/{ds}/exports`). Asynchronous: poll
/// `GET …/exports/{export_id}`, then download. The snapshot is fixed here, so
/// a newer run cannot change what the export contains.
async fn create_export(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<ExportIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let request = match exports::ExportRequest::from_params(&json!({
        "kind": body.kind,
        "format": body.format,
        "snapshot": body.snapshot,
    })) {
        Ok(request) => request,
        Err(message) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
    };
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    // Refuse a lake the download could never serve, before queueing work. An
    // S3 lake needs the org's export reader (#1240); its prefix rides the job.
    let tenant_prefix = exports::readers()
        .get(&dataset.org_id)
        .map(|reader| reader.prefix.clone());
    if let Err(message) = exports::artifact_location(
        &dataset.env,
        "probe",
        request.format,
        tenant_prefix.as_deref(),
    ) {
        return detail_err(StatusCode::NOT_IMPLEMENTED, message);
    }
    let requested = request.snapshot;
    let pinned = with_dataset_lake(dataset.clone(), move |session, _| {
        pinned_page_start(read::page_start(session, None), requested, || {
            session.snapshot_bounds().map_err(|e| e.to_string())
        })
    })
    .await;
    let snapshot = match pinned {
        Ok(Ok((snapshot, _))) => snapshot,
        Ok(Err(response)) | Err(response) => return *response,
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "exports require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let mut params = json!({
        "kind": request.kind,
        "format": request.format,
        "snapshot": snapshot,
    });
    if let Some(prefix) = tenant_prefix {
        params["tenant_prefix"] = json!(prefix);
    }
    match pg::enqueue(
        &client,
        &dataset.org_id,
        Some(dataset.id.as_str()),
        "export",
        0,
        None,
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                Some(&ds),
                "export.create",
                &json!({ "export_id": job.id, "snapshot": snapshot, "kind": request.kind, "format": request.format }),
            )
            .await;
            (
                StatusCode::ACCEPTED,
                Json(ExportQueued {
                    export_id: job.id,
                    snapshot,
                    state: job.state,
                }),
            )
                .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// The export job `export_id` of dataset `ds`, or the 404 for anything else:
/// another org's, another dataset's, or a job that is not an export.
async fn export_job(
    state: &AppState,
    org: &str,
    ds: &str,
    export_id: &str,
) -> Result<
    (
        pg::DatasetDetail,
        er_entities::job::Job,
        tokio_postgres::Client,
    ),
    Box<axum::response::Response>,
> {
    let dataset = dataset_for_lake(state, org, ds).await?;
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "exports require Postgres",
        )));
    };
    let client = connect_pg(dsn).await?;
    match pg::get_job(&client, &dataset.org_id, export_id).await {
        Ok(Some(job))
            if job.kind == "export" && job.dataset_id.as_deref() == Some(dataset.id.as_str()) =>
        {
            Ok((dataset, job, client))
        }
        Ok(_) => Err(Box::new(detail_err(
            StatusCode::NOT_FOUND,
            format!("no export '{export_id}'"),
        ))),
        Err(e) => Err(Box::new(pg_err(e))),
    }
}

/// Viewer+: one export's state, row count and expiry
/// (`GET /v1/orgs/{org}/datasets/{ds}/exports/{export_id}`).
async fn export_status(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, export_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (_, job, client) = match export_job(&state, &org, &ds, &export_id).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let rows = er_entities::task_instance::read::by_job(&client, &job.org_id, &job.id)
        .await
        .ok()
        .and_then(|tasks| {
            tasks.iter().find_map(|t| {
                t.counters
                    .as_ref()
                    .and_then(|c| c.get("rows"))
                    .and_then(Value::as_i64)
            })
        });
    let field = |key: &str| {
        job.params
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Json(ExportStatus {
        export_id: job.id.clone(),
        state: job.state.clone(),
        kind: field("kind"),
        format: field("format"),
        snapshot: job.params.get("snapshot").and_then(Value::as_i64),
        rows,
        error_class: job.error_class.clone(),
        created_at: job.created_at,
        finished_at: job.finished_at,
        expires_at: job.finished_at.map(exports::expires_at),
    })
    .into_response()
}

/// Viewer+: download a finished export's artifact
/// (`GET /v1/orgs/{org}/datasets/{ds}/exports/{export_id}/download`). A 409
/// until it has succeeded, and a 410 once its seven days are up.
async fn export_download(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, export_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (dataset, job, _client) = match export_job(&state, &org, &ds, &export_id).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    if job.state != "succeeded" {
        return detail_err(
            StatusCode::CONFLICT,
            format!("export '{export_id}' is {}, not succeeded", job.state),
        );
    }
    let expired = job
        .finished_at
        .is_none_or(|at| chrono::Utc::now() >= exports::expires_at(at));
    if expired {
        return detail_err(
            StatusCode::GONE,
            format!("export '{export_id}' has expired; create a new one"),
        );
    }
    let request = match exports::ExportRequest::from_params(&job.params) {
        Ok(request) => request,
        Err(message) => return detail_err(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    // The reader and its prefix come from THIS process's registry, never the
    // job params, and the reader is chosen by the dataset's org: a download for
    // one org assumes a role that IAM lets read only that org's exports.
    let reader = exports::readers().get(&dataset.org_id);
    let location = match exports::artifact_location(
        &dataset.env,
        &job.id,
        request.format,
        reader.map(|r| r.prefix.as_str()),
    ) {
        Ok(location) => location,
        Err(message) => return detail_err(StatusCode::NOT_IMPLEMENTED, message),
    };
    let gone = || {
        detail_err(
            StatusCode::GONE,
            format!("export '{export_id}' is no longer retained; create a new one"),
        )
    };
    // A missing artifact on an unexpired export is a 410 too: the retention
    // sweep or the bucket's lifecycle rule may have reached it first.
    let body = match (&location, reader) {
        (exports::ArtifactLocation::File(path), _) => match tokio::fs::File::open(path).await {
            Ok(file) => axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return gone(),
            Err(e) => {
                return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("export read: {e}"));
            }
        },
        (exports::ArtifactLocation::S3 { bucket, key }, Some(reader)) => {
            match exports::s3::open(&reader.role, bucket, key).await {
                Ok(object) => axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(
                    object.into_async_read(),
                )),
                Err(exports::s3::ReadError::Missing) => return gone(),
                Err(exports::s3::ReadError::Other(message)) => {
                    tracing::error!(error = %message, export_id = %export_id, "export download failed");
                    return detail_err(StatusCode::SERVICE_UNAVAILABLE, "export read failed");
                }
            }
        }
        (exports::ArtifactLocation::S3 { .. }, None) => {
            return detail_err(StatusCode::NOT_IMPLEMENTED, "this org has no export reader");
        }
    };
    let disposition = format!(
        "attachment; filename=\"{export_id}.{}\"",
        request.format.extension()
    );
    let mut response = axum::response::Response::new(body);
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static(request.format.content_type()),
    );
    if let Ok(value) = axum::http::HeaderValue::from_str(&disposition) {
        headers.insert(axum::http::header::CONTENT_DISPOSITION, value);
    }
    response
}

/// The query parameters of `match_scores_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct MatchScoresListQuery {
    /// Upper bound on match probability (0–1); a number.
    band_high: Option<String>,
    /// Lower bound on match probability (0–1); a number.
    band_low: Option<String>,
    /// The opaque `next_cursor` of the previous page; omit for the first page.
    cursor: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
}

/// Viewer+: active pairwise match scores (`GET /v1/orgs/{org}/datasets/{ds}/match-scores`).
/// Keyset page; query `cursor`, `limit`, `band_low`/`band_high` (probability
/// band). The band names must match what the BFF forwards
/// (`src/app/api/orgs/[org]/match-scores/route.ts`): a rename on one side only
/// drops the filter silently, which is what `min`/`max` here used to do.
async fn match_scores_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<MatchScoresListQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let (snapshot, after) = match read::page_start(session, params.cursor.as_deref()) {
            Ok(x) => x,
            Err(read::PageStartError::BadCursor) => {
                return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "invalid cursor");
            }
            Err(read::PageStartError::Lake(e)) => {
                return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}"));
            }
        };
        let limit = read::parse_limit(params.limit.as_deref());
        let band_low = read::parse_f64(params.band_low.as_deref());
        let band_high = read::parse_f64(params.band_high.as_deref());
        match read::match_scores_list(
            session,
            snapshot,
            after.as_deref(),
            band_low,
            band_high,
            limit,
        ) {
            Ok((items, next_cursor)) => Json(MatchScoresPage {
                items,
                snapshot,
                next_cursor,
            })
            .into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The gray band a labelling page was drawn from.
#[derive(Serialize, utoipa::ToSchema)]
struct LabelBand {
    min: f64,
    max: f64,
}

/// How many labels a tenant has, by origin.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct LabelOrigins {
    human: usize,
    reviewer: usize,
    llm: usize,
}

/// How much labelled signal a tenant has, split by verdict and origin.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct LabelCoverage {
    total: usize,
    matches: usize,
    non_matches: usize,
    by_origin: LabelOrigins,
}

/// `GET …/labeling/next`: the next uncertain pairs and the coverage so far.
#[derive(Serialize, utoipa::ToSchema)]
struct LabelingQueue {
    items: Vec<read::UncertainPair>,
    snapshot: i64,
    /// The `auto_merge` threshold the pairs are ordered around.
    threshold: f64,
    band: LabelBand,
    coverage: LabelCoverage,
}

/// The query parameters of `labeling_next`.
#[derive(Debug, Clone, Default, Deserialize)]
struct LabelingNextQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Upper bound on the probability band (0–1); a number.
    max: Option<String>,
    /// Lower bound on the probability band (0–1); a number, not below the review floor.
    min: Option<String>,
}

/// Viewer+: what to label next (`GET /v1/orgs/{org}/datasets/{ds}/labeling/next`).
///
/// Serves the pairs the model is LEAST sure about — nearest the decision
/// threshold first — with a coverage summary of the labels already recorded.
/// Pairs already labelled are excluded, so a session makes progress instead of
/// re-offering the same ten pairs.
///
/// The engine has always been able to learn from labels (`m_from_labels`,
/// `truth_space_from_labels_*` in dedupe-core) and there was no way to produce
/// any: the whole accuracy module had no caller outside dedupe-cli and its own
/// tests. This endpoint and `POST .../labels` are the missing input.
///
/// Coverage is reported rather than just a count because the SPLIT is what
/// decides whether the labels are worth training on: a set that is 95%
/// `no_match` teaches a model almost nothing about matches, and a single total
/// hides that completely.
async fn labeling_next(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<LabelingNextQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "labeling requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let config = match dataset_active_config(&client, &d).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let labels = match er_entities::pair_label::read::all(&client, &d.id).await {
        Ok(l) => l,
        Err(e) => return pg_err(e),
    };
    let coverage = label_coverage(&labels);
    let labelled: std::collections::BTreeSet<(String, String)> = labels
        .iter()
        .map(|l| (l.rec_a_key.clone(), l.rec_b_key.clone()))
        .collect();

    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match read::page_start(session, None) {
            Ok((snap, _)) => snap,
            Err(read::PageStartError::BadCursor) => {
                return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "invalid cursor");
            }
            Err(read::PageStartError::Lake(e)) => {
                return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}"));
            }
        };
        // The gray band is where a label is worth having: above `auto_merge` the
        // engine merges without asking and below `review_low` it never scored the
        // pair at all, so neither end teaches it anything. A caller may narrow
        // further but not widen past what was scored.
        let threshold = config.thresholds.auto_merge;
        let band_low = read::parse_f64(params.min.as_deref())
            .unwrap_or(config.thresholds.review_low)
            .max(config.thresholds.review_low);
        let band_high = read::parse_f64(params.max.as_deref()).unwrap_or(1.0);
        let limit = read::parse_limit(params.limit.as_deref());
        match read::uncertain_pairs(
            session,
            snapshot,
            threshold,
            (band_low, band_high),
            &labelled,
            limit,
        ) {
            Ok(items) => Json(LabelingQueue {
                items,
                snapshot,
                threshold,
                band: LabelBand {
                    min: band_low,
                    max: band_high,
                },
                coverage,
            })
            .into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// How much labelled signal a tenant has, split by verdict and origin.
///
/// Counted in Rust rather than aggregated in SQL because a control-plane read
/// declares `returns: entity`, and the training pass needs the rows whole
/// anyway.
fn label_coverage(labels: &[er_entities::pair_label::PairLabel]) -> LabelCoverage {
    let count = |f: &dyn Fn(&er_entities::pair_label::PairLabel) -> bool| {
        labels.iter().filter(|l| f(l)).count()
    };
    LabelCoverage {
        total: labels.len(),
        matches: count(&|l| l.verdict == "match"),
        non_matches: count(&|l| l.verdict == "no_match"),
        by_origin: LabelOrigins {
            human: count(&|l| l.origin == "human"),
            reviewer: count(&|l| l.origin == "reviewer"),
            llm: count(&|l| l.origin == "llm"),
        },
    }
}

#[derive(Deserialize)]
struct LabelIn {
    rec_a_key: String,
    rec_b_key: String,
    verdict: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    model_version: Option<String>,
    #[serde(default)]
    score_at_label: Option<f64>,
}

/// Steward+: record a verdict on a pair (`POST /v1/orgs/{org}/datasets/{ds}/labels`).
///
/// Upserts on the pair, so re-labelling corrects rather than stacks — two
/// contradictory rows for one pair would make the training set ambiguous with
/// no principled way to choose between them.
///
/// The endpoint canonicalises the pair (lower key first) before writing, because
/// `match_scores` stores pairs that way and a label recorded the other way round
/// would silently describe a pair nothing ever scored.
async fn create_label(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<LabelIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if !["match", "no_match"].contains(&body.verdict.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "verdict must be 'match' or 'no_match', not '{}' — a labeller who is unsure                  should skip, because a guessed label is indistinguishable afterwards from a                  confident one",
                body.verdict
            ),
        );
    }
    let (a, b) = canonical_pair(&body.rec_a_key, &body.rec_b_key);
    if a.is_empty() || b.is_empty() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "rec_a_key and rec_b_key are both required",
        );
    }
    if a == b {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a record cannot be labelled against itself",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "labeling requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match record_label(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        (&a, &b),
        &body.verdict,
        "human",
        &principal.actor,
        body.model_version.as_deref(),
        body.score_at_label,
        body.note.as_deref(),
    )
    .await
    {
        Ok(label) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "label.record",
                &json!({ "pair": [a, b], "verdict": body.verdict }),
            )
            .await;
            (
                StatusCode::CREATED,
                Json(er_entities::pair_label::PairLabelWire::from(&label)),
            )
                .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// `GET …/labels`: the recorded labels, newest first.
#[derive(Serialize, utoipa::ToSchema)]
struct LabelList {
    labels: Vec<er_entities::pair_label::PairLabelWire>,
}

/// The query parameters of `labels_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct LabelsListQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Only labels from this origin (`human`, `reviewer`, `llm`).
    origin: Option<String>,
    /// Only labels with this verdict (`match`, `no_match`).
    verdict: Option<String>,
}

/// Viewer+: the labels a tenant has recorded (`GET /v1/orgs/{org}/datasets/{ds}/labels`),
/// newest first, filterable by `verdict` and `origin`.
async fn labels_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<LabelsListQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "labeling requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let limit = read::parse_limit(params.limit.as_deref());
    match er_entities::pair_label::read::page(
        &client,
        &d.id,
        params.verdict.as_deref(),
        params.origin.as_deref(),
        limit,
    )
    .await
    {
        Ok(rows) => Json(LabelList {
            labels: rows
                .iter()
                .map(er_entities::pair_label::PairLabelWire::from)
                .collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// The pair, in the canonical order `match_scores` stores it.
fn canonical_pair(a: &str, b: &str) -> (String, String) {
    let (a, b) = (a.trim(), b.trim());
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

/// Record one label, upserting on the pair.
///
/// Shared by the explicit labelling endpoint and the implicit feedback a review
/// resolution produces, so both land in one table with their `origin` recorded
/// — which is what lets training weight or exclude a source later.
#[expect(
    clippy::too_many_arguments,
    reason = "every one is a column of the row being written; a struct here would               be indirection for its own sake"
)]
async fn record_label(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: Option<&str>,
    pair: (&str, &str),
    verdict: &str,
    origin: &str,
    actor: &str,
    model_version: Option<&str>,
    score_at_label: Option<f64>,
    note: Option<&str>,
) -> Result<er_entities::pair_label::PairLabel, tokio_postgres::Error> {
    let rows = er_entities::pair_label::create::record(
        client,
        &er_ids::new_v7(),
        org_id,
        dataset_id,
        pair.0,
        pair.1,
        verdict,
        origin,
        actor,
        model_version,
        score_at_label,
        note,
    )
    .await?;
    Ok(rows
        .into_iter()
        .next()
        .expect("the upsert always returns its row"))
}

/// The query parameters of `match_preview`.
#[derive(Debug, Clone, Default, Deserialize)]
struct MatchPreviewQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
}

/// Steward+: a READ-ONLY score-only match preview (frontend §7.16,
/// `GET /v1/orgs/{org}/datasets/{ds}/match-preview`). Runs the committed model over the current
/// corpus and returns the pairs it WOULD score, bucketed by the config
/// thresholds, with a sample carrying the evidence waterfall. Writes nothing —
/// no `match_scores` / `review_queue` / golden, no determinism-contract artifact.
/// `?limit=` caps the sample. The matcher is heavy + holds a !Send session, so it
/// runs on a blocking thread.
async fn match_preview(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<MatchPreviewQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "match preview requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match pg::get_org(&client, &org).await {
        Ok(Some(o)) if o.state == "active" => o,
        Ok(Some(o)) => {
            return detail_err(
                StatusCode::CONFLICT,
                format!("org '{org}' is {}; preview needs an active org", o.state),
            );
        }
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    };
    let env = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(d) => d.lake_env(),
        Err(r) => return *r,
    };
    let limit = read::parse_limit(params.limit.as_deref())
        .try_into()
        .unwrap_or(50usize);

    match er_obs::spawn_blocking_in_span(move || match_preview_blocking(&env, limit)).await {
        Ok(Ok(body)) => Json::<MatchPreviewView>(body).into_response(),
        Ok(Err(msg)) => detail_err(StatusCode::CONFLICT, msg),
        Err(e) => detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("preview task panicked: {e}"),
        ),
    }
}

/// The largest serialized `record` a resolve accepts (#1365). One record is a
/// few hundred bytes; 32 KiB is two orders of magnitude of headroom for wide
/// sources, and small enough that a resolve can never be used as a bulk
/// upload — the import path is for that.
pub const RESOLVE_MAX_RECORD_BYTES: usize = 32 * 1024;
/// The resolve route's body limit: the record plus its envelope (`source`,
/// `limit`), with room for JSON escaping. Anything larger is refused by the
/// extractor with 413 before the handler runs.
pub const RESOLVE_MAX_BODY_BYTES: usize = 2 * RESOLVE_MAX_RECORD_BYTES;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveIn {
    /// Which declared source's column names the record uses. Required, because
    /// the payload is mapped through that source's declared columns — the same
    /// mapping an ingested file goes through.
    source: String,
    /// The record itself, in that source's raw column names.
    record: Value,
    #[serde(default)]
    limit: Option<usize>,
}

/// Viewer+: resolve an UNSAVED record against the corpus
/// (`POST /v1/orgs/{org}/datasets/{ds}/resolve`).
///
/// The online half of the product: a form, an ingestion pipeline or a
/// middleware layer posts a record and learns which entity it belongs to, and
/// how confident that is, **before** saving it. This is how the engine embeds
/// in someone else's system rather than owning their data, and it is table
/// stakes for offering resolution as a service.
///
/// Viewer-level and read-only: asking who a record is writes nothing, the same
/// reasoning that makes the pre-merge report and the blocking estimate
/// viewer-accessible. A caller that wants the record *stored* sends it to the
/// import path afterwards — resolving and ingesting are deliberately separate,
/// so a lookup can never mutate the corpus it is asking about.
///
/// The payload goes through the same standardization and the same model the
/// batch path uses, so an online decision and a batch one agree. The response
/// carries the per-comparison evidence, so a caller can explain the decision it
/// just made. Person and account datasets both resolve, each against its own
/// standardized corpus.
///
/// `decision` is `auto_merge`, `review` or `reject` — the best candidate's band
/// under the dataset's thresholds — or `ambiguous` when candidates in two or
/// more different entities each clear `auto_merge`, so a person should decide.
///
/// Statuses: `409` while the dataset is not yet resolvable (no model or no
/// published config — a full run fixes it, as does an org or dataset that is
/// not active); `422` for a source the active config does not declare (the
/// detail lists the declared ones) or a `record` that is not an object; `500`
/// for a model or lake that will not load.
///
/// During a run, resolve reads the last committed lake snapshot, never a
/// half-written one; `snapshot` names it, so a caller can tell whether a newer
/// run has landed since.
///
/// One record per call: `413` for a `record` over 32 KiB serialized, or a body
/// over 64 KiB. Resolve calls do not count toward the record allowance — they
/// write nothing (#1365).
async fn resolve_record(
    principal: Principal,
    key_auth: Option<Extension<KeyAuth>>,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<ResolveIn>,
) -> impl IntoResponse {
    let handling = std::time::Instant::now();
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    if !body.record.is_object() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "record must be a JSON object of the source's columns",
        );
    }
    let record_bytes = body.record.to_string().len();
    if record_bytes > RESOLVE_MAX_RECORD_BYTES {
        return detail_err(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "record is {record_bytes} bytes; resolve accepts one record of at most {RESOLVE_MAX_RECORD_BYTES} — send batches through …/imports"
            ),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "resolve requires Postgres");
    };
    // The key's own connection and org row when it authenticated this request
    // (the guard has already held its org to the path's); otherwise, an
    // operator, a connection and a read of its own.
    let auth_ms = key_auth.as_ref().map(|Extension(k)| k.auth_ms);
    let (client, org_row) = match key_auth {
        Some(Extension(k)) if k.org.name == org => (k.client, k.org),
        _ => {
            let client = match connect_pg(dsn).await {
                Ok(c) => c,
                Err(r) => return *r,
            };
            match pg::get_org(&client, &org).await {
                Ok(Some(o)) => (std::sync::Arc::new(client), std::sync::Arc::new(o)),
                Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
                Err(e) => return pg_err(e),
            }
        }
    };
    if org_row.state != "active" {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "org '{org}' is {}; resolve needs an active org",
                org_row.state
            ),
        );
    }
    let env = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(d) => d.lake_env(),
        Err(r) => return *r,
    };
    drop(client);
    let looked_up = handling.elapsed();
    let limit = body.limit.unwrap_or(10).clamp(1, 100);
    let source = body.source.clone();
    let record = body.record.clone();

    let resolved =
        er_obs::spawn_blocking_in_span(move || resolve_blocking(&env, &source, &record, limit))
            .await;
    // One event per call with where the handler's time went, beside
    // er_cli's `resolve timings` for the resolve itself (#1429).
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    tracing::info!(
        auth_ms,
        lookup_ms = ms(looked_up),
        blocking_ms = ms(handling.elapsed().saturating_sub(looked_up)),
        "resolve request timings"
    );
    match resolved {
        Ok(Ok(body)) => Json::<er_cli::ResolveResult>(body).into_response(),
        Ok(Err((status, msg))) => detail_err(status, msg),
        Err(e) => detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("resolve task panicked: {e}"),
        ),
    }
}

/// The blocking half of [`resolve_record`].
/// A long-lived resolve session and its cache, per dataset lake (#1429).
type ResolveSlot =
    std::sync::Arc<std::sync::Mutex<Option<(dedupe_core::Session, er_cli::ResolveCache)>>>;

/// The resolve sessions, keyed by the dataset's whole lake env: a publish that
/// changes the config, model or lake changes the key, so it opens a fresh
/// session rather than reuse one built for the previous env. Opening a session
/// attaches the lake catalog and loads extensions, which was a large part of
/// every request's cost. The cache inside keeps the frozen term frequencies and
/// the corpus's blocking keys between requests (`er_cli::ResolveCache`).
static RESOLVE_SESSIONS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, ResolveSlot>>,
> = std::sync::LazyLock::new(Default::default);

/// Past this many envs (each publish makes a new one) the map is cleared, so
/// superseded sessions do not accumulate in a long-lived pod.
const RESOLVE_SESSIONS_MAX: usize = 32;

/// Whether a resolve session may be kept open between requests: only over a
/// catalog many processes can hold at once: Postgres, which every deployed lake
/// uses (`postgres:` + the libpq DSN, which is what provisioning writes since #1796; or `ducklake:postgres:`). A DuckDB-file catalog takes a process-wide lock, so a cached session
/// would shut the run that writes the lake out ("open lake: database error");
/// such a lake opens per request, as before.
fn resolve_session_cacheable(env: &Value) -> bool {
    env.get("ER_LAKE_CATALOG")
        .and_then(Value::as_str)
        .is_some_and(|catalog| {
            catalog.starts_with("postgres:") || catalog.starts_with("ducklake:postgres:")
        })
}

#[cfg(test)]
mod resolve_session_tests {
    use super::resolve_session_cacheable;

    /// #1429: only a multi-writer catalog keeps a resolve session open; a
    /// DuckDB-file catalog would lock the writer out.
    #[test]
    fn only_a_postgres_catalog_caches_resolve_sessions() {
        let env = |catalog: &str| serde_json::json!({ "ER_LAKE_CATALOG": catalog });
        assert!(resolve_session_cacheable(&env(
            "postgres:dbname=lake host=pg"
        )));
        // What Postgres-mode provisioning writes since #1796.
        assert!(resolve_session_cacheable(&env(
            "postgres:postgresql://u:p@pg:5432/er_t_acme?sslmode=require"
        )));
        // What provisioning actually writes. #1476 missed it, so er-dev never
        // cached (#1429).
        assert!(resolve_session_cacheable(&env(
            "ducklake:postgres:dbname=er_t_p3live host=pg"
        )));
        assert!(!resolve_session_cacheable(&env(
            "/var/lake/catalog.ducklake"
        )));
        assert!(!resolve_session_cacheable(&env("sqlite:meta.db")));
        assert!(!resolve_session_cacheable(&serde_json::json!({})));
    }
}

/// A DuckDB-file catalog's change stamp: the mtime and size of the catalog and
/// of its write-ahead log, where a commit can sit before a checkpoint. `None`
/// when the catalog is not a local file.
fn file_catalog_stamp(env: &Value) -> Option<String> {
    let catalog = env.get("ER_LAKE_CATALOG").and_then(Value::as_str)?;
    let stat = |path: &str| {
        std::fs::metadata(path).ok().map(|m| {
            let modified = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            format!("{modified}:{}", m.len())
        })
    };
    std::fs::metadata(catalog)
        .ok()
        .filter(std::fs::Metadata::is_file)?;
    Some(format!(
        "{}|{}",
        stat(catalog).unwrap_or_default(),
        stat(&format!("{catalog}.wal")).unwrap_or_default()
    ))
}

fn resolve_slot(env: &Value) -> ResolveSlot {
    let key = env.to_string();
    let mut sessions = RESOLVE_SESSIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !sessions.contains_key(&key) && sessions.len() >= RESOLVE_SESSIONS_MAX {
        sessions.clear();
    }
    std::sync::Arc::clone(sessions.entry(key).or_default())
}

fn resolve_blocking(
    env: &Value,
    source: &str,
    record: &Value,
    limit: usize,
) -> Result<er_cli::ResolveResult, (StatusCode, String)> {
    // The status map (#529): 409 when the dataset is not yet resolvable (no
    // model, no published config — a full run fixes it), 422 when the request
    // names a source the active config does not declare, 500 for anything the
    // caller cannot act on (an unreadable model, a lake that will not open).
    let not_ready = |m: String| (StatusCode::CONFLICT, m);
    let internal = |m: String| (StatusCode::INTERNAL_SERVER_ERROR, m);
    let load_started = std::time::Instant::now();
    let s = |k: &str| env.get(k).and_then(Value::as_str).filter(|v| !v.is_empty());
    let model_path = s("ER_MODEL_PATH")
        .ok_or_else(|| not_ready("no model yet (ER_MODEL_PATH); run a full run first".into()))?;
    let tf_path = s("ER_TF_PATH")
        .ok_or_else(|| not_ready("no model yet (ER_TF_PATH); run a full run first".into()))?;
    let config_path = s("ER_CONFIG_PATH")
        .ok_or_else(|| not_ready("no published config yet (ER_CONFIG_PATH)".into()))?;

    let settings_json =
        std::fs::read_to_string(model_path).map_err(|e| internal(format!("read model: {e}")))?;
    let config_text =
        std::fs::read_to_string(config_path).map_err(|e| internal(format!("read config: {e}")))?;
    let config = er_config::load_config_str(&config_text)
        .map_err(|e| internal(format!("config: {}", errfmt::chain(&e))))?;
    if !config.sources.contains_key(source) {
        let known: Vec<&str> = config.sources.keys().map(String::as_str).collect();
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "source {source:?} is not declared in the active config (declared: {})",
                known.join(", ")
            ),
        ));
    }
    // The same reader the run's work order uses (#856), so the probe and the
    // run standardize against byte-identical dictionaries.
    let dictionary = |key: &str, ignore_words: bool| {
        s(key)
            .map(|p| er_cli::read_dictionary_file(std::path::Path::new(p), ignore_words))
            .transpose()
            .map(Option::unwrap_or_default)
            .map_err(|e| internal(format!("{e:#}")))
    };
    let lexicon = dictionary("ER_LEXICON_PATH", false)?;
    let ignore_words = dictionary("ER_IGNORE_WORDS_PATH", true)?;
    // The model, config and dictionaries are read per request; their cost is
    // logged beside er_cli's "resolve timings" (#1429).
    tracing::info!(
        load_ms = load_started.elapsed().as_secs_f64() * 1000.0,
        lexicon_rows = lexicon.len(),
        ignore_words = ignore_words.len(),
        "resolve inputs loaded"
    );
    let model = er_cli::MatchModel {
        settings_json: &settings_json,
        tf_csv_path: std::path::Path::new(tf_path),
        model_version: s("ER_MODEL_VERSION").unwrap_or("v0001"),
        tf_snapshot_id: s("ER_TF_SNAPSHOT_ID").unwrap_or("tf"),
    };
    let dictionaries = er_cli::Dictionaries {
        lexicon: &lexicon,
        ignore_words: &ignore_words,
    };
    // A DuckDB-file catalog: a session kept between requests must not hold the
    // lake, whose lock would shut the writing run out. It keeps an in-memory
    // session that attaches only when the catalog changes, to list the corpus's
    // data files and copy the membership, then detaches (#1429).
    if !resolve_session_cacheable(env)
        && let Some(stamp) = file_catalog_stamp(env)
    {
        let slot = resolve_slot(env);
        let mut held = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.is_none() {
            let memory = dedupe_core::Session::open_in_memory(
                dedupe_core::session::SessionOptions::deterministic().with_baked_extensions(),
            )
            .map_err(|e| internal(format!("resolve session: {e}")))?;
            *held = Some((memory, er_cli::ResolveCache::persistent()));
        }
        let Some((session, cache)) = held.as_mut() else {
            return Err(internal("resolve session missing".into()));
        };
        if cache.detached_stamp() != Some(stamp.as_str())
            && cache.refused_stamp() != Some(stamp.as_str())
        {
            let attached = er_cli::attach_lake(
                session,
                s("ER_LAKE_CATALOG").unwrap_or_default(),
                s("ER_LAKE_DATA_PATH").unwrap_or_default(),
                s("ER_LAKE_CATALOG_SCHEMA"),
            )
            .and_then(|()| er_cli::detach_corpus(session, &config, &stamp));
            // Always release the catalog, whatever the refresh did.
            let released = session.detach_lake();
            match (attached, released) {
                (Ok(Ok(detached)), Ok(())) => cache.set_detached(Some(detached)),
                (Ok(Err(reason)), Ok(())) => {
                    tracing::warn!(%reason, "resolve reads this dataset through the lake");
                    cache.refuse(&stamp);
                }
                (Err(e), _) => {
                    *held = None;
                    return Err(internal(format!("resolve refresh: {e:#}")));
                }
                (_, Err(e)) => {
                    *held = None;
                    return Err(internal(format!("resolve refresh: {e}")));
                }
            }
        }
        if let Some((session, cache)) = held.as_mut()
            && cache.detached_stamp() == Some(stamp.as_str())
        {
            let result = er_cli::resolve_record_cached(
                cache,
                session,
                &config,
                &model,
                source,
                record,
                dictionaries,
                limit,
            );
            if result.is_err() {
                *held = None;
            }
            return result.map_err(|e| internal(format!("{e:#}")));
        }
        // Refused at this stamp: resolve through the lake for this call.
    }
    if !resolve_session_cacheable(env) {
        let session = crate::schema::open_lake_env(env).map_err(internal)?;
        return er_cli::resolve_record(
            &session,
            &config,
            &model,
            source,
            record,
            er_cli::Dictionaries {
                lexicon: &lexicon,
                ignore_words: &ignore_words,
            },
            limit,
        )
        .map_err(|e| internal(format!("{e:#}")));
    }
    // One resolve at a time per dataset: the session is not shareable, and the
    // lock is what lets it and its cache live across requests.
    let slot = resolve_slot(env);
    let mut held = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if held.is_none() {
        let session = crate::schema::open_lake_env(env).map_err(internal)?;
        *held = Some((session, er_cli::ResolveCache::persistent()));
    }
    let Some((session, cache)) = held.as_mut() else {
        return Err(internal("resolve session missing".into()));
    };
    let result = er_cli::resolve_record_cached(
        cache,
        session,
        &config,
        &model,
        source,
        record,
        er_cli::Dictionaries {
            lexicon: &lexicon,
            ignore_words: &ignore_words,
        },
        limit,
    );
    // A failed resolve may have left the session in an unknown state (an
    // aborted transaction, a lost catalog connection), so the next request
    // opens a fresh one rather than inherit it.
    if result.is_err() {
        *held = None;
    }
    result.map_err(|e| internal(format!("{e:#}")))
}

/// The query parameters of `blocking_estimate`.
#[derive(Debug, Clone, Default, Deserialize)]
struct BlockingEstimateQuery {
    /// How many of the largest blocks to report; an integer.
    largest: Option<String>,
}

/// Viewer+: what a run would cost before it runs
/// (`GET /v1/orgs/{org}/datasets/{ds}/blocking-estimate`). Query: `largest` (how many
/// pathological blocks to name, default 5).
///
/// The competitor's answer to a large corpus is a hard three-hour cap on
/// analysis, with the documented workaround "split your dataset with filters or
/// raise the confidence floor" — two guesses made blind. Blocking decides the
/// entire cost of a run, so the useful thing is the number up front: how many
/// pairs each rule generates, how many it adds that no earlier rule already
/// found, and which single key is large enough to dominate everything.
///
/// Read-only, and viewer-level for the same reason the pre-merge report is:
/// estimating a cost writes nothing.
async fn blocking_estimate(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<BlockingEstimateQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "blocking estimate requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match pg::get_org(&client, &org).await {
        Ok(Some(o)) if o.state == "active" => o,
        Ok(Some(o)) => {
            return detail_err(
                StatusCode::CONFLICT,
                format!(
                    "org '{org}' is {}; an estimate needs an active org",
                    o.state
                ),
            );
        }
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    };
    let env = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(d) => d.lake_env(),
        Err(r) => return *r,
    };
    let largest = params
        .largest
        .as_ref()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5)
        .min(50);

    match er_obs::spawn_blocking_in_span(move || blocking_estimate_blocking(&env, largest)).await {
        Ok(Ok(body)) => Json::<er_cli::BlockingEstimate>(body).into_response(),
        Ok(Err(msg)) => detail_err(StatusCode::CONFLICT, msg),
        Err(e) => detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("estimate task panicked: {e}"),
        ),
    }
}

/// The blocking half of [`blocking_estimate`]: open the org's lake and model,
/// take the blocking rules from the model the run will actually use, and count.
///
/// The rules come from the model rather than the config because the model is
/// what executes — asking the config would estimate a run nobody is going to
/// perform.
fn blocking_estimate_blocking(
    env: &Value,
    largest: usize,
) -> Result<er_cli::BlockingEstimate, String> {
    let s = |k: &str| env.get(k).and_then(Value::as_str).filter(|v| !v.is_empty());
    let model_path =
        s("ER_MODEL_PATH").ok_or("no model yet (ER_MODEL_PATH); publish or compile one first")?;
    let settings_json =
        std::fs::read_to_string(model_path).map_err(|e| format!("read model: {e}"))?;

    // The rules the model blocks on, in its own order — the marginal counts are
    // order-dependent, so reading them from anywhere else would mislead.
    let parsed: Value =
        serde_json::from_str(&settings_json).map_err(|e| format!("model is not JSON: {e}"))?;
    let rules: Vec<String> = parsed
        .get("blocking_rules_to_generate_predictions")
        .and_then(Value::as_array)
        .map(|rules| {
            rules
                .iter()
                .filter_map(|r| {
                    r.as_str().map(str::to_string).or_else(|| {
                        r.get("blocking_rule")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if rules.is_empty() {
        return Err("the active model declares no blocking rules".to_string());
    }

    // The config chooses the corpus: an account dataset's is its own relation
    // (#1368).
    let config_path = s("ER_CONFIG_PATH").ok_or("org env missing ER_CONFIG_PATH")?;
    let config_text =
        std::fs::read_to_string(config_path).map_err(|e| format!("read config: {e}"))?;
    let config = er_config::load_config_str(&config_text)
        .map_err(|e| format!("config: {}", errfmt::chain(&e)))?;
    let session = crate::schema::open_lake_env(env)?;
    er_cli::estimate_blocking(&session, &config, &settings_json, &rules, largest)
        .map_err(|e| format!("{e:#}"))
}

/// The blocking half of [`match_preview`]: open the org lake + frozen model from
/// its env, read the thresholds from its config, run the read-only
/// `er_cli::preview_match`, and render the JSON body. Any missing input (no
/// trained model yet) returns a human string the handler maps to 409.
fn match_preview_blocking(env: &Value, limit: usize) -> Result<MatchPreviewView, String> {
    let s = |k: &str| env.get(k).and_then(Value::as_str).filter(|v| !v.is_empty());
    let model_path =
        s("ER_MODEL_PATH").ok_or("no trained model yet (ER_MODEL_PATH); run a full run first")?;
    let tf_path =
        s("ER_TF_PATH").ok_or("no trained model yet (ER_TF_PATH); run a full run first")?;
    let config_path = s("ER_CONFIG_PATH").ok_or("org env missing ER_CONFIG_PATH")?;

    let settings_json =
        std::fs::read_to_string(model_path).map_err(|e| format!("read model: {e}"))?;
    let config_text =
        std::fs::read_to_string(config_path).map_err(|e| format!("read config: {e}"))?;
    let config = er_config::load_config_str(&config_text)
        .map_err(|e| format!("config: {}", errfmt::chain(&e)))?;
    let session = crate::schema::open_lake_env(env)?;
    let model = er_cli::MatchModel {
        settings_json: &settings_json,
        tf_csv_path: std::path::Path::new(tf_path),
        model_version: s("ER_MODEL_VERSION").unwrap_or("v0001"),
        tf_snapshot_id: s("ER_TF_SNAPSHOT_ID").unwrap_or("tf"),
    };
    let preview = er_cli::preview_match(
        &session,
        &config,
        &model,
        config.thresholds.review_low,
        config.thresholds.auto_merge,
        limit,
    )
    .map_err(|e| format!("preview: {e:#}"))?;

    Ok(MatchPreviewView {
        total: preview.total,
        would_auto_merge: preview.would_auto_merge,
        would_review: preview.would_review,
        sample: preview.sample.iter().map(PreviewPairView::from).collect(),
    })
}

/// One sampled pair from a match preview.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct PreviewPairView {
    rec_a_key: String,
    rec_b_key: String,
    match_probability: f64,
    /// The display integer of `match_probability`.
    confidence: i64,
    /// The comparison evidence; null if it was not valid JSON.
    evidence: Value,
}

impl From<&er_cli::PreviewPair> for PreviewPairView {
    fn from(p: &er_cli::PreviewPair) -> Self {
        Self {
            rec_a_key: p.rec_a_key.clone(),
            rec_b_key: p.rec_b_key.clone(),
            match_probability: p.match_probability,
            confidence: dedupe_core::confidence::Confidence::from_probability(p.match_probability)
                .display(),
            evidence: serde_json::from_str::<Value>(&p.evidence).unwrap_or(Value::Null),
        }
    }
}

/// `GET …/match-preview`: what the active model would do to the current lake.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct MatchPreviewView {
    total: usize,
    would_auto_merge: usize,
    would_review: usize,
    sample: Vec<PreviewPairView>,
}

/// `GET …/records?key=…`: the standardized records found, snapshot-pinned.
#[derive(Serialize, utoipa::ToSchema)]
struct RecordsByKey {
    /// One object per found record: `record_key` plus the dataset entity
    /// type's standardized columns, so the keys depend on that type.
    items: Vec<Value>,
    snapshot: i64,
}

/// Viewer+: standardized source records by `record_key`
/// (`GET /v1/orgs/{org}/datasets/{ds}/records?key=…`, `key` repeats, capped at 50). Not
/// paginated — a bounded lookup. Returns `{ items, snapshot }`.
async fn records_by_key(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        let keys = read::keys_from_query(query.as_deref());
        let account = dataset.entity_type == "account";
        match read::records_by_key(session, snapshot, &keys, account) {
            Ok(items) => Json(RecordsByKey { items, snapshot }).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// Resolve `(snapshot, after)` from the `cursor` query param, or a ready error
/// response (422 bad cursor, 503 lake). Shared by the keyset read handlers.
fn page_or_err(
    session: &dedupe_core::Session,
    cursor: Option<&str>,
) -> Result<(i64, Option<String>), Box<axum::response::Response>> {
    match read::page_start(session, cursor) {
        Ok(x) => Ok(x),
        Err(read::PageStartError::BadCursor) => Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid cursor",
        ))),
        Err(read::PageStartError::Lake(e)) => Err(Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("lake: {e}"),
        ))),
    }
}

/// `{ items, next_cursor }` for a keyset reader result (the reviews/assertions/
/// imports envelope — no `snapshot` key, matching the Python readapi).
fn page_envelope(r: Result<(Vec<Value>, Option<String>), String>) -> axum::response::Response {
    match r {
        Ok((items, next_cursor)) => {
            Json(json!({ "items": items, "next_cursor": next_cursor })).into_response()
        }
        Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
    }
}

/// `GET …/reviews`: one keyset page of the review queue.
#[derive(Serialize, utoipa::ToSchema)]
struct ReviewPage {
    items: Vec<read::ReviewItem>,
    snapshot: i64,
    next_cursor: Option<String>,
    /// Open unscored escalations a probability band hid (0 with no band).
    unscored_hidden: i64,
}

/// The query parameters of `reviews_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct ReviewsListQuery {
    /// The opaque `next_cursor` of the previous page; omit for the first page.
    cursor: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// Upper bound on match probability (0–1); a number.
    max_probability: Option<String>,
    /// Lower bound on match probability (0–1); a number.
    min_probability: Option<String>,
    /// Only reviews escalated for this reason.
    reason: Option<String>,
    /// Only reviews in this status.
    status: Option<String>,
}

/// Viewer+: the open-review queue (`GET /v1/orgs/{org}/datasets/{ds}/reviews`).
async fn reviews_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<ReviewsListQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let (snapshot, after) = match page_or_err(session, params.cursor.as_deref()) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let limit = read::parse_limit(params.limit.as_deref());
        // The confidence band (O6). A steward with a 40,000-item queue wants the
        // high-confidence tail first — it clears fastest — and the queue was FIFO
        // by id with no way to say so.
        let probability = |v: Option<&String>| v.and_then(|v| v.trim().parse::<f64>().ok());
        fn text(v: Option<&String>) -> Option<&str> {
            v.map(String::as_str).filter(|v| !v.trim().is_empty())
        }
        let filters = read::ReviewFilters {
            status: text(params.status.as_ref()),
            reason: text(params.reason.as_ref()),
            min_probability: probability(params.min_probability.as_ref()),
            max_probability: probability(params.max_probability.as_ref()),
        };
        let band = (filters.min_probability, filters.max_probability);
        if let (Some(lo), Some(hi)) = band
            && lo > hi
        {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("min_probability {lo} is above max_probability {hi}; the band is empty"),
            );
        }
        let (items, next_cursor) =
            match read::reviews_list(session, snapshot, after.as_deref(), filters, limit) {
                Ok(page) => page,
                Err(e) => {
                    return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}"));
                }
            };
        // What the band HIDES, reported rather than left to be discovered. A
        // `never_unsatisfiable` escalation carries no probability (it is a
        // structural contradiction, not a scored pair), so it is in no band — and
        // it is the highest-priority item in the queue. Silently removing it behind
        // a slider is how it goes unanswered forever.
        let unscored_hidden = if band.0.is_some() || band.1.is_some() {
            read::unscored_open_reviews(session, snapshot).unwrap_or(0)
        } else {
            0
        };
        Json(ReviewPage {
            items,
            snapshot,
            next_cursor,
            unscored_hidden,
        })
        .into_response()
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// Viewer+: one review by id (`GET /v1/orgs/{org}/datasets/{ds}/reviews/{review_id}`), 404 if absent.
async fn review_detail(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, review_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        match read::review_get(session, snapshot, &review_id) {
            Ok(Some(r)) => Json(read::ReviewItem::from(r)).into_response(),
            Ok(None) => detail_err(StatusCode::NOT_FOUND, format!("no review '{review_id}'")),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// `GET …/reviews/{review_id}/merge-group`: the union of both sides' entities.
#[derive(Serialize, utoipa::ToSchema)]
struct ReviewMergeGroup {
    /// Records-by-key items (each record's values, keyed by the dataset's
    /// entity type), each stamped with the `entity_id` it belongs to.
    items: Vec<Value>,
    /// The union's size before the key cap truncated `items`.
    total: usize,
    snapshot: i64,
}

/// Viewer+: the review merge dialog's group
/// (`GET /v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/merge-group`) — the
/// union of BOTH sides' entity memberships with values, so the dialog edits the
/// merge that would actually land, not just the pair the review names.
async fn review_merge_group(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, review_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        let account = dataset.entity_type == "account";
        match read::merge_group(session, snapshot, &review_id, account) {
            Ok(Some(read::MergeGroup::Group { items, total })) => Json(ReviewMergeGroup {
                items,
                total,
                snapshot,
            })
            .into_response(),
            Ok(Some(read::MergeGroup::NoPair)) => detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "this review is about an entity rather than a pair of records",
            ),
            Ok(None) => detail_err(StatusCode::NOT_FOUND, format!("no review '{review_id}'")),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The query parameters of `assertions_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct AssertionsListQuery {
    /// The opaque `next_cursor` of the previous page; omit for the first page.
    cursor: Option<String>,
    /// `true` to include retracted assertions.
    include_retracted: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
}

/// Viewer+: the assertion ledger (`GET /v1/orgs/{org}/datasets/{ds}/assertions`), active-only
/// unless `?include_retracted=true`.
async fn assertions_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<AssertionsListQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let (snapshot, after) = match page_or_err(session, params.cursor.as_deref()) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let include_retracted = matches!(params.include_retracted.as_deref(), Some("true" | "1"));
        let limit = read::parse_limit(params.limit.as_deref());
        page_envelope(read::assertions_list(
            session,
            snapshot,
            include_retracted,
            after.as_deref(),
            limit,
        ))
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The upload cap, mirrored client-side by the BFF so an oversize file fails
/// before it crosses the wire. Enforced here two ways: as the route's body limit
/// (so a lying `content-length` cannot get past the server) and as a running
/// count while the part streams to disk. Overridable per state via
/// [`AppState::with_max_import_bytes`].
pub const DEFAULT_MAX_IMPORT_BYTES: usize = 256 * 1024 * 1024;

/// An org's ACTIVE published config, parsed. Drafts do not count: a request is
/// only served against the config the running pipeline actually uses.
///
/// Takes the already-fetched [`pg::OrgDetail`] rather than an org name, because
/// `pg::get_config_version` keys on the org **id** while the org registry
/// is keyed by **name** — a footgun that reaching through the row avoids, and
/// that `org_source_ranks` tripped over before this existed.
/// A DATASET's active published config, parsed — [`org_active_config`]'s
/// dataset-scoped twin, reading the version pointer off the dataset row.
pub(crate) async fn dataset_active_config(
    client: &tokio_postgres::Client,
    d: &pg::DatasetDetail,
) -> Result<er_config::Config, Box<axum::response::Response>> {
    let Some(active) = d.active_config_version else {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "no published config; publish a config version first",
        )));
    };
    let detail = match pg::get_config_version(client, &d.id, active).await {
        Ok(Some(v)) => v,
        Ok(None) => {
            return Err(Box::new(detail_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("active config version {active} is missing"),
            )));
        }
        Err(e) => return Err(Box::new(pg_err(e))),
    };
    load_config_str(&detail.yaml).map_err(|e| {
        Box::new(detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("active config does not load: {}", errfmt::chain(&e)),
        ))
    })
}

/// The active config of an org's DEFAULT dataset.
///
/// A compatibility shim for the callers that are still org-driven — the S3
/// poller sweeps orgs, and `source_priority` is asked for by org — now that
/// config versions are addressed by dataset. It resolves the default dataset
/// rather than taking one, which is the same answer those callers got before
/// datasets existed. The clean-break phase removes it along with the org's
/// own `active_config_version` mirror; everything dataset-scoped already
/// calls [`dataset_active_config`].
pub(crate) async fn org_active_config(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
) -> Result<er_config::Config, Box<axum::response::Response>> {
    let Some(active) = org_row.active_config_version else {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "no published config; publish a config version first",
        )));
    };
    let Ok(Some(ds_id)) = pg::default_dataset_id(client, &org_row.id).await else {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the org has no default dataset to read a config from",
        )));
    };
    let yaml = match pg::get_config_version(client, &ds_id, active).await {
        Ok(Some(d)) => d.yaml,
        Ok(None) => {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "config version {active} is missing for org '{}'",
                    org_row.name
                ),
            )));
        }
        Err(e) => return Err(Box::new(pg_err(e))),
    };
    load_config_str(&yaml).map_err(|e| Box::new(config_invalid(&e).into_response()))
}

fn valid_source_segment(source: &str) -> bool {
    !source.is_empty()
        && source
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The checks every delivery shares, whatever shape it arrived in: the org
/// exists and is active, the source is declared in the ACTIVE config, and the
/// org has a `drop_root` to land into (created if absent).
///
/// Shared by the file upload and the JSON push so the two cannot drift: a
/// delivery accepted one way and refused the other would be a surprise, and the
/// `source` value becomes a path segment in both.
pub(crate) async fn delivery_preconditions(
    client: &tokio_postgres::Client,
    org: &str,
    ds: &str,
    source: &str,
) -> Result<(pg::OrgDetail, pg::DatasetDetail, er_config::Config, String), Box<Refusal>> {
    let org_row = org_or_404(client, org).await?;
    if org_row.state != "active" {
        return Err(Refusal::new(
            StatusCode::CONFLICT,
            format!(
                "org '{org}' is {}; imports are accepted only when active",
                org_row.state
            ),
        ));
    }
    let d = dataset_or_404(client, &org_row, ds).await?;
    if d.state != "active" {
        return Err(Refusal::new(
            StatusCode::CONFLICT,
            format!(
                "dataset '{ds}' is {}; imports are accepted only when active",
                d.state
            ),
        ));
    }
    let config = dataset_active_config(client, &d).await?;
    if !config.sources.contains_key(source) {
        let known: Vec<&str> = config.sources.keys().map(String::as_str).collect();
        return Err(Refusal::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "source '{source}' is not in the active config (known: {}); \
                 publish a config version containing sources.{source} first",
                known.join(", ")
            ),
        ));
    }
    let Some(drop_root) = d.drop_root.clone() else {
        return Err(Refusal::new(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("dataset '{ds}' has no drop_root to land a delivery into"),
        ));
    };
    // The source is a key of the active config, so it cannot traverse; assert it
    // anyway, because this value becomes a path segment.
    if !valid_source_segment(source) {
        return Err(Refusal::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("source '{source}' is not a valid path segment"),
        ));
    }
    if let Err(e) = tokio::fs::create_dir_all(&drop_root).await {
        return Err(Refusal::new(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("drop_root {drop_root} is not writable: {e}"),
        ));
    }
    Ok((org_row, d, config, drop_root))
}

/// Publish immutable bytes and their manifest before enqueueing their consumer.
pub(crate) struct StagedDelivery<'a> {
    pub(crate) org: &'a str,
    pub(crate) org_id: &'a str,
    pub(crate) source: &'a str,
    pub(crate) delivery_id: &'a str,
    pub(crate) dataset_id: &'a str,
    pub(crate) config_version: Option<i64>,
    pub(crate) drop_root: &'a str,
    pub(crate) spec: &'a er_config::SourceSpec,
    pub(crate) bytes: u64,
    /// The audit action naming how it arrived (`import.upload` / `import.push`
    /// / `import.s3`).
    pub(crate) action: &'a str,
    /// The caller's `Idempotency-Key`, already validated. A retry carrying the
    /// same key and the same bytes is handed the ORIGINAL receipt instead of a
    /// second run; the same key with different bytes is a 409 (#1011).
    pub(crate) client_key: Option<&'a str>,
}

/// The `Idempotency-Key` request header, if present: 1–255 visible ASCII
/// characters. Each command establishes the key's scope before persisting it.
pub(crate) fn idempotency_key(
    headers: &axum::http::HeaderMap,
) -> Result<Option<String>, Box<axum::response::Response>> {
    let Some(value) = headers.get("idempotency-key") else {
        return Ok(None);
    };
    match value.to_str() {
        Ok(key)
            if !key.is_empty() && key.len() <= 255 && key.bytes().all(|b| b.is_ascii_graphic()) =>
        {
            Ok(Some(key.to_owned()))
        }
        _ => Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Idempotency-Key must be 1-255 visible ASCII characters",
        ))),
    }
}

/// The delivery modes. Only `upsert` exists: rows add or replace records by
/// their source record key, and nothing absent from a delivery is deleted.
/// `full_refresh` — deleting what a delivery omits — is refused by name rather
/// than accepted and ignored, because an ignored full refresh leaves records
/// the caller believes are gone; an interrupted upload under it would delete
/// live data. Delete explicitly with `POST …/records/delete`.
fn delivery_mode(mode: Option<&str>) -> Result<(), Box<axum::response::Response>> {
    match mode {
        None | Some("upsert") => Ok(()),
        Some("full_refresh") => Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "mode 'full_refresh' is not supported: deliveries upsert by record key and never \
             delete what they omit; remove records with POST …/records/delete",
        ))),
        Some(other) => Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown delivery mode '{other}'; the only mode is 'upsert'"),
        ))),
    }
}

/// `202` from a source delivery: the published delivery and the run queued
/// to consume it.
#[derive(Serialize, utoipa::ToSchema)]
struct DeliveryAccepted {
    delivery_id: String,
    job: er_entities::job::JobWire,
}

/// An accepted delivery: the id it is known by (the ORIGINAL one on an
/// Idempotency-Key replay), its job, and whether this request was a replay.
pub(crate) struct Accepted {
    pub(crate) delivery_id: String,
    pub(crate) job: er_entities::job::Job,
    pub(crate) replayed: bool,
}

/// The `202` for an accepted delivery, marked when it is a replay.
fn accepted_response(accepted: &Accepted) -> axum::response::Response {
    let mut headers = axum::http::HeaderMap::new();
    if accepted.replayed {
        headers.insert(
            "idempotent-replayed",
            axum::http::HeaderValue::from_static("true"),
        );
    }
    (
        StatusCode::ACCEPTED,
        headers,
        Json(DeliveryAccepted {
            delivery_id: accepted.delivery_id.clone(),
            job: er_entities::job::JobWire::from(&accepted.job),
        }),
    )
        .into_response()
}

pub(crate) async fn finish_delivery(
    client: &tokio_postgres::Client,
    actor: &str,
    trace_context: Option<&str>,
    d: &StagedDelivery<'_>,
) -> axum::response::Response {
    match accept_delivery(client, actor, trace_context, d).await {
        Ok(accepted) => accepted_response(&accepted),
        Err(refusal) => *refusal,
    }
}

/// Publish the staged bytes, queue their run, and say what was accepted.
pub(crate) async fn accept_delivery(
    client: &tokio_postgres::Client,
    actor: &str,
    trace_context: Option<&str>,
    d: &StagedDelivery<'_>,
) -> Result<Accepted, Box<axum::response::Response>> {
    let StagedDelivery {
        org,
        org_id,
        source,
        delivery_id,
        dataset_id,
        config_version,
        drop_root,
        spec,
        bytes,
        action,
        client_key,
    } = *d;
    let root = std::path::PathBuf::from(drop_root);
    let dataset = dataset_id.to_owned();
    let source_name = source.to_owned();
    let id = delivery_id.to_owned();
    let spec = spec.clone();
    let pin = match er_obs::spawn_blocking_in_span(move || {
        delivery::publish(&root, &dataset, &source_name, &id, &spec)
    })
    .await
    {
        Ok(Ok(pin)) => pin,
        result => {
            tracing::warn!(error = ?result, "delivery publication failed; retained files permit recovery");
            return Err(Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                "cannot publish the delivery",
            )));
        }
    };
    // One stable key per accepted delivery, never per source. An enqueue retry
    // re-finds this consumer without collapsing distinct accepted deliveries.
    // A caller's Idempotency-Key replaces it, scoped to the dataset and source
    // so the jobs table's (org, key) unique cannot collide across them.
    let idem = match client_key {
        Some(key) => format!("client-delivery:{dataset_id}:{source}:{key}"),
        None => format!("delivery:{delivery_id}"),
    };
    let ds = Some(dataset_id);
    let kind = "run_all_incremental";
    let mut params = pin.params();
    source_activation::pin_version(&mut params, kind, config_version);
    let job = match pg::enqueue(
        client,
        org_id,
        ds,
        kind,
        0,
        Some(&idem),
        Some(&params),
        pg::Provenance {
            created_by: Some(actor),
            trace_context,
        },
    )
    .await
    {
        Ok(j) => j,
        Err(e) => return Err(Box::new(pg_err(e))),
    };
    // The key already named a job: this request is a retry of it, or a misuse.
    let original = job.params.get("delivery");
    let original_id = original
        .and_then(|p| p.get("delivery_id"))
        .and_then(Value::as_str);
    if client_key.is_some() && original_id != Some(delivery_id) {
        // Ours is published but referenced by nothing; drop it so a replay
        // costs no storage. Best-effort: an orphan is harmless, only wasteful.
        let root = std::path::PathBuf::from(drop_root);
        let id = delivery_id.to_owned();
        let _ = er_obs::spawn_blocking_in_span(move || delivery::discard(&root, &id)).await;
        let same_bytes = original
            .and_then(|p| p.get("sha256"))
            .and_then(Value::as_str)
            == Some(pin.sha256.as_str());
        if !same_bytes {
            return Err(Box::new(detail_err(
                StatusCode::CONFLICT,
                format!(
                    "Idempotency-Key was already used for a different {source} delivery \
                     ({}); send a new key for new data",
                    original_id.unwrap_or("unknown")
                ),
            )));
        }
        return Ok(Accepted {
            delivery_id: original_id.unwrap_or_default().to_string(),
            job,
            replayed: true,
        });
    }
    let _ = pg::audit(
        client,
        actor,
        Some(org),
        None,
        action,
        &json!({
            "source": source,
            "delivery_id": delivery_id,
            "bytes": bytes,
            "job_id": job.id,
        }),
    )
    .await;
    // `import.received` (O3c) — the delivery is committed to the drop root and
    // its run is queued. Deliberately NOT "the import finished": that is a
    // different question and `job.succeeded` already answers it, keyed by the
    // `job_id` this payload carries so a subscriber can correlate the two.
    //
    // Both delivery paths reach here (the CSV upload and the JSON push), which
    // is why the emit is in `finish_delivery` rather than in either endpoint —
    // the same reason E9a put the preconditions here.
    if let Err(e) = webhook::emit(
        client,
        org_id,
        ds,
        org,
        "import.received",
        &json!({
            "source": source,
            "delivery_id": delivery_id,
            "bytes": bytes,
            "job_id": job.id,
        }),
    )
    .await
    {
        tracing::warn!(er.org = %org, er.source = %source, error = %e, "the import.received webhook was not queued");
    }
    Ok(Accepted {
        delivery_id: delivery_id.to_string(),
        job,
        replayed: false,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushRecordsIn {
    /// Which declared source these records belong to; their keys are that
    /// source's raw column names.
    source: String,
    /// `upsert` (the default and only mode): records add or replace by record
    /// key; nothing a delivery omits is deleted.
    #[serde(default)]
    mode: Option<String>,
    /// The records. Each is an object of that source's raw columns — the same
    /// shape a row of its CSV would have.
    records: Vec<Value>,
}

/// Steward+: push records as JSON (`POST /v1/orgs/{org}/datasets/{ds}/records:ingest`).
///
/// The write half of the batch API. Before this, data could only arrive as a
/// file: there was no way for a pipeline to hand records over programmatically,
/// which is the integration every data service is asked for first.
///
/// It deliberately takes the SAME path a file does — the records are rendered
/// into the source's declared CSV shape, staged into the drop root, and a run
/// is enqueued. Landing them into the lake directly from the API would mean the
/// API competing for the per-tenant writer lock the dispatcher holds, and a
/// second ingest path to keep honest against the first.
///
/// The CSV columns come from the source's DECLARED mapping rather than from the
/// records' own keys, so a record that omits a column lands as empty rather than
/// shifting every later column — and an unexpected key is reported instead of
/// being silently dropped.
///
/// Retry contract (#1011): send an `Idempotency-Key` header (1–255 visible ASCII
/// characters, scoped to this dataset and source). A retry with the same key and
/// the same records returns the original `202` receipt — same `delivery_id`, same
/// job — with `Idempotent-Replayed: true`, and queues nothing; the same key with
/// different records is a `409`. At most 10,000 records per push.
async fn push_records(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    Json(body): Json<PushRecordsIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let client_key = match idempotency_key(&headers) {
        Ok(k) => k,
        Err(r) => return *r,
    };
    if let Err(r) = delivery_mode(body.mode.as_deref()) {
        return *r;
    }
    if body.records.is_empty() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "records must not be empty",
        );
    }
    if body.records.len() > MAX_PUSHED_RECORDS {
        return detail_err(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "{} records exceeds the {MAX_PUSHED_RECORDS}-record cap for one push; \
                 send a file for a bulk load",
                body.records.len()
            ),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "imports require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let (org_row, d, config, drop_root) =
        match delivery_preconditions(&client, &org, &ds, &body.source).await {
            Ok(t) => t,
            Err(r) => return r.into_response(),
        };
    let spec = &config.sources[&body.source];

    // The columns this source declares, in a stable order: its record id, its
    // updated-at stamp, then every mapped column. Taken from the config rather
    // than from the records so a missing value is an empty cell, not a shift —
    // and factored with the Salesforce extract, which must render the same
    // order or its deliveries would shift columns silently.
    let columns = crate::extract_params::source_csv_columns(spec);

    let mut csv = String::new();
    csv.push_str(&columns.join(","));
    csv.push('\n');
    for (i, record) in body.records.iter().enumerate() {
        let Some(object) = record.as_object() else {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("record {i} is not a JSON object"),
            );
        };
        // An unexpected key is reported, not dropped: silently ignoring it would
        // mean a caller believing it sent data the pipeline never saw.
        if let Some(unknown) = object.keys().find(|k| !columns.contains(k)) {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "record {i} has column {unknown:?}, which source '{}' does not declare \
                     (declared: {})",
                    body.source,
                    columns.join(", ")
                ),
            );
        }
        let row: Vec<String> = columns
            .iter()
            .map(|column| csv_cell(object.get(column)))
            .collect();
        csv.push_str(&row.join(","));
        csv.push('\n');
    }

    let delivery_id = er_ids::new_v7();
    let temp_path = format!("{drop_root}/.{}.{delivery_id}.csv.part", body.source);
    let bytes = csv.len() as u64;
    if let Err(e) = tokio::fs::write(&temp_path, csv.as_bytes()).await {
        return detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("cannot write into {drop_root}: {e}"),
        );
    }
    // Judged by what it would add to the org's records (#1667), so one push
    // cannot carry an org past its limit; refused whole, nothing queued.
    if let Some(refused) =
        staged_delivery_refusal(&client, &org_row, &d, &body.source, spec, &temp_path).await
    {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return refused;
    }
    finish_delivery(
        &client,
        &principal.actor,
        principal.trace_context.as_deref(),
        &StagedDelivery {
            org: &org,
            org_id: &org_row.id,
            source: &body.source,
            delivery_id: &delivery_id,
            dataset_id: &d.id,
            config_version: d
                .active_config_version
                .filter(|_| state.write_accepted_config_pins),
            drop_root: &drop_root,
            spec,
            bytes,
            action: "import.push",
            client_key: client_key.as_deref(),
        },
    )
    .await
}

/// Render one JSON value as a CSV cell: quoted when it has to be, empty for
/// null or a missing key. Numbers and booleans render as themselves so a caller
/// does not have to stringify everything.
fn csv_cell(value: Option<&Value>) -> String {
    let raw = match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    };
    if raw.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw
    }
}

/// How many records one JSON push may carry. A bigger load belongs in a file:
/// this body is buffered and parsed in memory, while the upload path streams.
const MAX_PUSHED_RECORDS: usize = 10_000;

/// The query parameters of `upload_import`.
#[derive(Debug, Clone, Default, Deserialize)]
struct UploadImportQuery {
    /// The source system.
    source: Option<String>,
    /// `upsert` (the default and only mode): rows add or replace by record
    /// key; nothing the file omits is deleted.
    mode: Option<String>,
}

/// Steward+: upload one source's delivery
/// (`POST /v1/orgs/{org}/datasets/{ds}/imports?source=<source>`), then enqueue the run that
/// picks it up.
///
/// This is the HTTP half of ingest. Bytes are staged under a private name,
/// then `finish_delivery` publishes an immutable file and manifest before it
/// queues the exact consumer. Concurrent deliveries cannot replace its input.
///
/// The response mirrors what the BFF and its mock already consume:
/// `202 {"delivery_id": …, "job": {…}}`.
///
/// Status contract (the BFF maps each one): **202** accepted · **409** org not
/// active, or an `Idempotency-Key` already used for different bytes · **413**
/// over the state's import cap · **422** missing `source`, no `file` part, a
/// source absent from the active config, an unsupported `mode` or a malformed
/// key · **503** the org has no `drop_root` to land into. The same
/// `Idempotency-Key` with the same bytes returns the original receipt, as
/// `records/ingest` does.
async fn upload_import(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<UploadImportQuery>,
    headers: axum::http::HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> impl IntoResponse {
    use tokio::io::AsyncWriteExt;

    let cap = state.max_import_bytes;
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let client_key = match idempotency_key(&headers) {
        Ok(k) => k,
        Err(r) => return *r,
    };
    if let Err(r) = delivery_mode(params.mode.as_deref()) {
        return *r;
    }
    let Some(source) = params.source.as_deref().filter(|s| !s.is_empty()) else {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "source is required");
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "imports require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let (org_row, d, config, drop_root) =
        match delivery_preconditions(&client, &org, &ds, source).await {
            Ok(t) => t,
            Err(r) => return r.into_response(),
        };
    if let Some(refused) = allowance_refusal(&client, &org_row).await {
        return refused;
    }
    let delivery_id = er_ids::new_v7();
    let temp_path = format!("{drop_root}/.{source}.{delivery_id}.csv.part");

    // Stream the `file` part to the temp path. Chunked rather than buffered: the
    // cap is 256 MiB and a handler must not hold that per concurrent upload.
    let mut wrote: Option<u64> = None;
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                // A body over the route's limit surfaces here, not as a clean EOF.
                let status = if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    StatusCode::PAYLOAD_TOO_LARGE
                } else {
                    StatusCode::UNPROCESSABLE_ENTITY
                };
                return detail_err(status, format!("malformed multipart body: {e}"));
            }
        };
        if field.name() != Some("file") {
            continue;
        }
        let mut file = match tokio::fs::File::create(&temp_path).await {
            Ok(f) => f,
            Err(e) => {
                return detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("cannot write into {drop_root}: {e}"),
                );
            }
        };
        let mut total: u64 = 0;
        let mut field = field;
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    total += chunk.len() as u64;
                    if total > cap as u64 {
                        let _ = tokio::fs::remove_file(&temp_path).await;
                        return detail_err(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            format!("imports are capped at {cap} bytes"),
                        );
                    }
                    if let Err(e) = file.write_all(&chunk).await {
                        let _ = tokio::fs::remove_file(&temp_path).await;
                        return detail_err(
                            StatusCode::SERVICE_UNAVAILABLE,
                            format!("cannot write into {drop_root}: {e}"),
                        );
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = tokio::fs::remove_file(&temp_path).await;
                    let status = if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                        StatusCode::PAYLOAD_TOO_LARGE
                    } else {
                        StatusCode::UNPROCESSABLE_ENTITY
                    };
                    return detail_err(status, format!("truncated upload: {e}"));
                }
            }
        }
        if let Err(e) = file.flush().await {
            let _ = tokio::fs::remove_file(&temp_path).await;
            return detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("cannot write into {drop_root}: {e}"),
            );
        }
        wrote = Some(total);
        break;
    }
    let Some(bytes_written) = wrote else {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a file part named 'file' is required",
        );
    };
    // The check above refuses an org already at its limit before 256 MiB is
    // streamed; this one judges the file by what it would add (#1667).
    if let Some(refused) = staged_delivery_refusal(
        &client,
        &org_row,
        &d,
        source,
        &config.sources[source],
        &temp_path,
    )
    .await
    {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return refused;
    }
    finish_delivery(
        &client,
        &principal.actor,
        principal.trace_context.as_deref(),
        &StagedDelivery {
            org: &org,
            org_id: &org_row.id,
            source,
            delivery_id: &delivery_id,
            dataset_id: &d.id,
            config_version: d
                .active_config_version
                .filter(|_| state.write_accepted_config_pins),
            drop_root: &drop_root,
            spec: &config.sources[source],
            bytes: bytes_written,
            action: "import.upload",
            client_key: client_key.as_deref(),
        },
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadIn {
    /// The declared source the file delivers.
    source: String,
    /// The file's exact size in bytes.
    bytes: u64,
    /// The file's SHA-256, hex. Completion refuses anything else.
    sha256: String,
}

/// An upload session: where its parts go and which have arrived.
#[derive(Serialize, utoipa::ToSchema)]
struct UploadSession {
    upload_id: String,
    source: String,
    bytes: u64,
    sha256: String,
    /// Every part but the last is exactly this many bytes.
    part_size: u64,
    part_count: u64,
    /// PUT each part's bytes here, replacing `{part}` with 1..=part_count.
    part_url: String,
    /// The parts already stored, ascending: a resuming client sends the rest.
    parts_received: Vec<u64>,
    /// RFC 3339. Past it every call but abort is a 410.
    expires_at: String,
}

/// One stored part.
#[derive(Serialize, utoipa::ToSchema)]
struct UploadPart {
    part: u64,
    bytes: u64,
    /// The part's SHA-256 as received — compare with your copy.
    sha256: String,
}

/// An aborted upload.
#[derive(Serialize, utoipa::ToSchema)]
struct UploadAborted {
    upload_id: String,
    state: &'static str,
}

fn upload_err(e: &uploads::UploadError) -> axum::response::Response {
    match e {
        uploads::UploadError::NotFound => detail_err(StatusCode::NOT_FOUND, "no such upload"),
        uploads::UploadError::Expired => detail_err(StatusCode::GONE, e.to_string()),
        uploads::UploadError::Invalid(msg) => {
            detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg.clone())
        }
        uploads::UploadError::Io(_) | uploads::UploadError::Json(_) => {
            tracing::warn!(error = %errfmt::chain(e), "upload storage failed");
            detail_err(StatusCode::SERVICE_UNAVAILABLE, "upload storage failed")
        }
    }
}

fn upload_view(
    org: &str,
    ds: &str,
    session: &uploads::Session,
    parts_received: Vec<u64>,
) -> UploadSession {
    UploadSession {
        upload_id: session.upload_id.clone(),
        source: session.source.clone(),
        bytes: session.bytes,
        sha256: session.sha256.clone(),
        part_size: session.part_size,
        part_count: session.part_count,
        part_url: format!(
            "/v1/orgs/{org}/datasets/{ds}/uploads/{}/parts/{{part}}",
            session.upload_id
        ),
        parts_received,
        expires_at: chrono::DateTime::from_timestamp(session.expires_at, 0)
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            .unwrap_or_default(),
    }
}

/// The dataset an upload call is scoped to, and its drop root.
async fn upload_scope(
    state: &AppState,
    org: &str,
    ds: &str,
) -> Result<
    (
        tokio_postgres::Client,
        pg::OrgDetail,
        pg::DatasetDetail,
        String,
    ),
    Box<axum::response::Response>,
> {
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "uploads require Postgres",
        )));
    };
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    let d = dataset_or_404(&client, &org_row, ds).await?;
    let Some(root) = d.drop_root.clone() else {
        return Err(Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("dataset '{ds}' has no drop_root to stage uploads into"),
        )));
    };
    Ok((client, org_row, d, root))
}

/// Steward+: open a resumable upload (`POST /v1/orgs/{org}/datasets/{ds}/uploads`)
/// for a file larger than one import request allows (#1012). Declare the
/// `source`, the exact `bytes` and the `sha256`; the 201 says how to split the
/// file (`part_size`, `part_count`) and where each part goes (`part_url`). Send
/// the parts in any order and resend any that fail, `GET` the upload to see
/// which arrived, then `POST …/complete`. A session expires 24 hours after it
/// opens; its parts are swept after that. At most 10,000 parts of 64 MiB.
async fn create_upload(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<UploadIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "uploads require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    // The same refusals an import gets: unknown source, inactive dataset, no
    // drop root — before any session exists.
    let (org_row, d, _, drop_root) =
        match delivery_preconditions(&client, &org, &ds, &body.source).await {
            Ok(t) => t,
            Err(r) => return r.into_response(),
        };
    if let Some(refused) = allowance_refusal(&client, &org_row).await {
        return refused;
    }
    let root = std::path::PathBuf::from(&drop_root);
    let part_cap = state.max_import_bytes as u64;
    let dataset_id = d.id.clone();
    let opened = er_obs::spawn_blocking_in_span(move || {
        uploads::open(
            &root,
            &dataset_id,
            &body.source,
            body.bytes,
            &body.sha256,
            part_cap,
        )
    })
    .await;
    match opened {
        Ok(Ok(session)) => (
            StatusCode::CREATED,
            Json(upload_view(&org, &ds, &session, Vec::new())),
        )
            .into_response(),
        Ok(Err(e)) => upload_err(&e),
        Err(_) => detail_err(StatusCode::SERVICE_UNAVAILABLE, "upload storage failed"),
    }
}

/// Steward+: an upload's state (`GET /v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}`),
/// including `parts_received` — what a client resuming after an interruption
/// does not need to send again.
async fn get_upload(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, upload_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let (_, _, d, drop_root) = match upload_scope(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let root = std::path::PathBuf::from(drop_root);
    let loaded = er_obs::spawn_blocking_in_span(move || {
        let session = uploads::load(&root, &d.id, &upload_id)?;
        let parts = uploads::received(&root, &session)?;
        Ok::<_, uploads::UploadError>((session, parts))
    })
    .await;
    match loaded {
        Ok(Ok((session, parts))) => Json(upload_view(&org, &ds, &session, parts)).into_response(),
        Ok(Err(e)) => upload_err(&e),
        Err(_) => detail_err(StatusCode::SERVICE_UNAVAILABLE, "upload storage failed"),
    }
}

/// Steward+: store one part
/// (`PUT /v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}/parts/{part}`), the
/// raw bytes as `application/octet-stream`. A part must be exactly its size —
/// `part_size`, or the remainder for the last — and re-sending a part replaces
/// it, so retrying after a lost response is always safe.
async fn put_upload_part(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, upload_id, part)): Path<(String, String, String, String)>,
    body: axum::body::Body,
) -> impl IntoResponse {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Ok(part) = part.parse::<u64>() else {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "part must be a number");
    };
    let (_, _, d, drop_root) = match upload_scope(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let root = std::path::PathBuf::from(drop_root);
    let session = match uploads::load(&root, &d.id, &upload_id) {
        Ok(s) => s,
        Err(e) => return upload_err(&e),
    };
    if let Err(e) = uploads::check_part(&session, part) {
        return upload_err(&e);
    }
    let staged = match uploads::part_staging(&root, &session, part) {
        Ok(p) => p,
        Err(e) => return upload_err(&e),
    };
    let expected = uploads::expected_part_bytes(&session, part);
    let mut file = match tokio::fs::File::create(&staged).await {
        Ok(f) => f,
        Err(e) => return upload_err(&e.into()),
    };
    let mut total = 0u64;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                let _ = tokio::fs::remove_file(&staged).await;
                return detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("truncated part: {}", errfmt::chain(&e)),
                );
            }
        };
        total += chunk.len() as u64;
        if total > expected {
            let _ = tokio::fs::remove_file(&staged).await;
            return detail_err(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("part {part} must be {expected} bytes"),
            );
        }
        if let Err(e) = file.write_all(&chunk).await {
            let _ = tokio::fs::remove_file(&staged).await;
            return upload_err(&e.into());
        }
    }
    if let Err(e) = file.flush().await {
        return upload_err(&e.into());
    }
    drop(file);
    let committed = er_obs::spawn_blocking_in_span(move || {
        uploads::commit_part(&root, &session, part, &staged)
    })
    .await;
    match committed {
        Ok(Ok((bytes, sha256))) => Json(UploadPart {
            part,
            bytes,
            sha256,
        })
        .into_response(),
        Ok(Err(e)) => upload_err(&e),
        Err(_) => detail_err(StatusCode::SERVICE_UNAVAILABLE, "upload storage failed"),
    }
}

/// Steward+: finish an upload
/// (`POST /v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}/complete`). Every
/// part must be present and the assembled file must match the declared size
/// and `sha256`, or this is a 422 naming what is missing or wrong — the parts
/// are kept, so resend the bad one and complete again. Success is the same
/// `202` receipt an import returns, and the same validation and run follow.
/// Completing again returns that same receipt rather than a second delivery.
async fn complete_upload(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, upload_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let (client, _, d, drop_root) = match upload_scope(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let root = std::path::PathBuf::from(&drop_root);
    let session = match uploads::load(&root, &d.id, &upload_id) {
        Ok(s) => s,
        Err(e) => return upload_err(&e),
    };
    // Already completed: answer from the receipt, as an Idempotency-Key replay
    // of an import would.
    match uploads::receipt(&root, &session) {
        Ok(Some((delivery_id, job_id))) => {
            return match pg::get_job(&client, &d.org_id, &job_id).await {
                Ok(Some(job)) => accepted_response(&Accepted {
                    delivery_id,
                    job,
                    replayed: true,
                }),
                Ok(None) => detail_err(StatusCode::NOT_FOUND, "the upload's job is gone"),
                Err(e) => pg_err(e),
            };
        }
        Ok(None) => {}
        Err(e) => return upload_err(&e),
    }
    let (org_row, d, config, drop_root) =
        match delivery_preconditions(&client, &org, &ds, &session.source).await {
            Ok(t) => t,
            Err(r) => return r.into_response(),
        };
    let delivery_id = er_ids::new_v7();
    let staged = format!("{drop_root}/.{}.{delivery_id}.csv.part", session.source);
    let assembled = {
        let root = std::path::PathBuf::from(&drop_root);
        let session = session.clone();
        let dest = std::path::PathBuf::from(&staged);
        er_obs::spawn_blocking_in_span(move || uploads::assemble(&root, &session, &dest)).await
    };
    match assembled {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return upload_err(&e),
        Err(_) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, "upload storage failed"),
    }
    // Opening the session could not know the file's records; the assembled
    // file is judged by what it would add (#1667). The parts are kept, so the
    // same upload completes once the allowance allows it.
    if let Some(refused) = staged_delivery_refusal(
        &client,
        &org_row,
        &d,
        &session.source,
        &config.sources[&session.source],
        &staged,
    )
    .await
    {
        let _ = tokio::fs::remove_file(&staged).await;
        return refused;
    }
    // The upload id is the delivery's idempotency key: a second complete —
    // a retry after a lost response — converges on the first's receipt.
    let key = format!("upload-{upload_id}");
    let accepted = match accept_delivery(
        &client,
        &principal.actor,
        principal.trace_context.as_deref(),
        &StagedDelivery {
            org: &org,
            org_id: &org_row.id,
            source: &session.source,
            delivery_id: &delivery_id,
            dataset_id: &d.id,
            config_version: d
                .active_config_version
                .filter(|_| state.write_accepted_config_pins),
            drop_root: &drop_root,
            spec: &config.sources[&session.source],
            bytes: session.bytes,
            action: "import.upload_session",
            client_key: Some(&key),
        },
    )
    .await
    {
        Ok(a) => a,
        // Parts are kept on a refusal, for a retry; expiry sweeps them.
        Err(refusal) => return *refusal,
    };
    // A delivery holds the bytes now: record the receipt, reclaim the parts.
    if let Err(e) = uploads::finish(&root, &session, &accepted.delivery_id, &accepted.job.id) {
        tracing::warn!(error = %errfmt::chain(&e), "an upload's parts were not reclaimed");
    }
    accepted_response(&accepted)
}

/// Steward+: abandon an upload and delete its parts
/// (`DELETE /v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}`). Idempotent, and
/// allowed after expiry.
async fn abort_upload(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, upload_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let (_, _, d, drop_root) = match upload_scope(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let root = std::path::PathBuf::from(drop_root);
    // Only this dataset's session may be removed: a foreign id reads absent.
    match uploads::load(&root, &d.id, &upload_id) {
        Ok(_) | Err(uploads::UploadError::Expired) => {}
        Err(e) => return upload_err(&e),
    }
    match uploads::remove(&root, &upload_id) {
        Ok(()) => Json(UploadAborted {
            upload_id,
            state: "aborted",
        })
        .into_response(),
        Err(e) => upload_err(&e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WritebackPolicyIn {
    /// The Salesforce connection, which must belong to this org.
    connection_id: String,
    /// `Lead`, `Contact` or `Account`.
    object: String,
    /// One of the master election policies; defaults to the platform default.
    #[serde(default)]
    election_policy: Option<String>,
    /// Provider fields a merge may write on the master.
    writeback_allowlist: Vec<String>,
    /// Canonical attribute → provider field.
    field_mapping: std::collections::BTreeMap<String, String>,
}

/// A writeback policy revision.
#[derive(Serialize, utoipa::ToSchema)]
struct WritebackPolicyView {
    /// The revision id a merge preview binds.
    id: String,
    connection_id: String,
    object: String,
    election_policy: String,
    writeback_allowlist: Value,
    field_mapping: Value,
    created_by: String,
    /// RFC 3339.
    created_at: String,
}

impl From<&er_entities::writeback_policy::WritebackPolicy> for WritebackPolicyView {
    fn from(p: &er_entities::writeback_policy::WritebackPolicy) -> Self {
        Self {
            id: p.id.clone(),
            connection_id: p.salesforce_connection_id.clone(),
            object: p.object.clone(),
            election_policy: p.election_policy.clone(),
            writeback_allowlist: p.writeback_allowlist.clone(),
            field_mapping: p.field_mapping.clone(),
            created_by: p.created_by.clone(),
            created_at: pg::ts(&p.created_at),
        }
    }
}

/// The active writeback policies of a dataset.
#[derive(Serialize, utoipa::ToSchema)]
struct WritebackPolicyList {
    items: Vec<WritebackPolicyView>,
}

/// One merge preview, without its member snapshots.
#[derive(Serialize, utoipa::ToSchema)]
struct MergePreviewSummary {
    id: String,
    connection_id: String,
    object: String,
    entity_id: String,
    /// Name it to approve or reject.
    fingerprint: String,
    /// `planned`, `approved`, `rejected` or `superseded`.
    status: String,
    master_record_key: String,
    member_count: i64,
    /// Match evidence: for each victim, its strongest scored edge to another
    /// member, then the weakest of those. Null when absent.
    score: Option<f64>,
    /// Who decided it — a principal, or `policy:<rule id>` for an
    /// auto-approval.
    decided_by: Option<String>,
    lake_snapshot: i64,
    /// The writeback policy revision it was built under.
    policy_revision: String,
    /// RFC 3339.
    created_at: String,
}

impl From<&er_entities::merge_preview::MergePreview> for MergePreviewSummary {
    fn from(p: &er_entities::merge_preview::MergePreview) -> Self {
        Self {
            id: p.id.clone(),
            connection_id: p.salesforce_connection_id.clone(),
            object: p.object.clone(),
            entity_id: p.entity_id.clone(),
            fingerprint: p.fingerprint.clone(),
            status: p.status.clone(),
            master_record_key: p.master_record_key.clone(),
            member_count: p.member_count,
            score: p.score,
            decided_by: p.decided_by.clone(),
            lake_snapshot: p.lake_snapshot,
            policy_revision: p.writeback_policy_id.clone(),
            created_at: pg::ts(&p.created_at),
        }
    }
}

/// A page of merge previews.
#[derive(Serialize, utoipa::ToSchema)]
struct MergePreviewPage {
    items: Vec<MergePreviewSummary>,
    /// Pass as `cursor` for the next page; null on the last.
    next_cursor: Option<String>,
}

/// One state change in a preview's history.
#[derive(Serialize, utoipa::ToSchema)]
struct MergePreviewEvent {
    from_status: Option<String>,
    to_status: String,
    fingerprint: String,
    actor: String,
    /// RFC 3339.
    at: String,
}

/// A merge preview in full: what approving it would do.
#[derive(Serialize, utoipa::ToSchema)]
struct MergePreviewDetail {
    summary: MergePreviewSummary,
    /// The members' synchronized preimages, the master and the policy inputs
    /// (the persisted proposal).
    proposal: Value,
    /// Provider field → `{before, after}` on the master.
    field_changes: Value,
    /// Related-record counts per member; null while `related_counts_state` is
    /// `unavailable`.
    related_counts: Option<Value>,
    related_counts_state: String,
    decided_by: Option<String>,
    decision_reason: Option<String>,
    history: Vec<MergePreviewEvent>,
    /// The apply to Salesforce, once one has begun (#995).
    apply: Option<MergeApplyView>,
}

/// An apply's outcome.
#[derive(Serialize, utoipa::ToSchema)]
struct MergeApplyView {
    /// `applying`, `applied`, `failed`, `skipped_stale` or `applied_externally`.
    status: String,
    /// Why it settled as it did.
    detail: Option<String>,
}

/// The query parameters of `merge_previews_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct MergePreviewsQuery {
    /// Only previews in this state.
    status: Option<String>,
    /// The `next_cursor` of the previous page.
    cursor: Option<String>,
    /// Maximum items, 1–200; default 50.
    limit: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewDecisionIn {
    /// The fingerprint of the preview being decided — what the caller saw.
    fingerprint: String,
    #[serde(default)]
    reason: Option<String>,
}

/// Admin+: set the writeback policy for one connection's object
/// (`PUT /v1/orgs/{org}/datasets/{ds}/writeback/policies`). Appends a new
/// revision; previews built under the previous one can no longer be approved.
/// Without a policy nothing is proposed for that object.
async fn put_writeback_policy(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<WritebackPolicyIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    if !matches!(body.object.as_str(), "Lead" | "Contact" | "Account") {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "object must be Lead, Contact or Account",
        );
    }
    let election = body
        .election_policy
        .clone()
        .unwrap_or_else(|| er_golden::DEFAULT_MASTER_ELECTION_POLICY.to_string());
    if !er_golden::MASTER_ELECTION_POLICIES.contains(&election.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "election_policy must be one of {}",
                er_golden::MASTER_ELECTION_POLICIES.join(", ")
            ),
        );
    }
    let valid_field = |f: &str| {
        let mut b = f.bytes();
        b.next().is_some_and(|c| c.is_ascii_alphabetic())
            && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
            && !f.eq_ignore_ascii_case("Id")
            && !f.eq_ignore_ascii_case("SystemModstamp")
    };
    if let Some(bad) = body
        .writeback_allowlist
        .iter()
        .chain(body.field_mapping.values())
        .find(|f| !valid_field(f))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "{bad:?} is not a writable provider field name (Id and SystemModstamp never are)"
            ),
        );
    }
    if let Some(bad) = body
        .field_mapping
        .keys()
        .find(|k| !preview_job::golden_columns_for_object(&body.object).contains(&k.as_str()))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "field_mapping key {bad:?} is not a {} golden record column (one of: {})",
                body.object,
                preview_job::golden_columns_for_object(&body.object).join(", ")
            ),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "writeback requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(d) => d,
        Err(r) => return *r,
    };
    match pg::list_salesforce_connections(&client, &org_row.id).await {
        Ok(conns) if conns.iter().any(|c| c.id == body.connection_id && c.active) => {}
        Ok(_) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "connection_id names no active connection of this org",
            );
        }
        Err(e) => return pg_err(e),
    }
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::append_writeback_policy(
        &client,
        &org_row.id,
        &d.id,
        &body.connection_id,
        &body.object,
        &election,
        &json!(body.writeback_allowlist),
        &json!(body.field_mapping),
        &principal.actor,
    )
    .await
    {
        Ok(p) => Json(WritebackPolicyView::from(&p)).into_response(),
        Err(e) => pg_err(e),
    }
}

/// `POST …/merge-previews/generate`: the job that will build previews.
#[derive(Serialize, utoipa::ToSchema)]
struct PreviewsGenerating {
    job_id: String,
    state: String,
}

/// Steward+: build merge previews from the dataset's latest results
/// (`POST /v1/orgs/{org}/datasets/{ds}/merge-previews/generate`). Queues a
/// `merge_preview` job that reads every run since the last checkpoint and
/// proposes one merge per (entity, connection, object) group; poll the job,
/// then list previews. Calling again with nothing new — the same checkpoint
/// and policy revisions — returns the same job.
/// Nothing is written to Salesforce.
async fn generate_merge_previews(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "generate merge previews") {
        return *r;
    }
    // One pending generation per dataset and checkpoint: a repeat call while
    // it is queued converges on the same job.
    let checkpoint = match pg::preview_watermark(&client, &org_row.id, &d.id).await {
        Ok(w) => w.map_or_else(
            || "start".to_string(),
            |w| format!("{}:{}", w.snapshot_end, w.run_id),
        ),
        Err(e) => return pg_err(e),
    };
    // The key covers everything the result depends on: the checkpoint and
    // the active policy revisions. Same inputs → the same job; a new run or a
    // new policy → a new generation.
    let revisions = match pg::active_writeback_policies(&client, &org_row.id, &d.id).await {
        Ok(p) => p.into_iter().map(|p| p.id).collect::<Vec<_>>().join(","),
        Err(e) => return pg_err(e),
    };
    // Upsert policies ride the same job (#998), so their revisions are part
    // of what the result depends on.
    let upsert_revisions =
        match er_entities::upsert_policy::read::active(&client, &org_row.id, &d.id).await {
            Ok(p) => p.into_iter().map(|p| p.id).collect::<Vec<_>>().join(","),
            Err(e) => return pg_err(e),
        };
    let idem = format!(
        "merge-preview:{}:{checkpoint}:{revisions}:{upsert_revisions}",
        d.id
    );
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "merge_preview",
        0,
        Some(&idem),
        None,
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(PreviewsGenerating {
                job_id: job.id,
                state: job.state,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// One compensation step of an undo.
#[derive(Serialize, utoipa::ToSchema)]
struct MergeRestoreStepView {
    /// `never_assert`, `undelete`, `recreate` or `revert_master`.
    kind: String,
    /// The Salesforce id acted on (the record key for `never_assert`).
    target_id: String,
    /// `in_flight`, `done` or `failed`.
    status: String,
    outcome: Option<String>,
    /// For `recreate`: the new Salesforce id of the recreated record.
    new_id: Option<String>,
}

/// The undo of an applied merge.
#[derive(Serialize, utoipa::ToSchema)]
struct MergeRestoreView {
    /// `restoring`, `restored`, `partial` or `failed`.
    status: String,
    /// What was refused rather than overwritten.
    #[schema(value_type = Vec<Object>)]
    conflicts: Value,
    detail: Option<String>,
    steps: Vec<MergeRestoreStepView>,
    /// Always false: records the merge reparented to the master stay there.
    related_records_reverted: bool,
    /// The job working on it, when this request queued one.
    job_id: Option<String>,
}

async fn restore_view(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
    apply_id: &str,
    job_id: Option<String>,
) -> Result<Option<MergeRestoreView>, tokio_postgres::Error> {
    let Some(r) = er_entities::merge_restore::read::by_apply(client, org_id, dataset_id, apply_id)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    let steps = er_entities::merge_restore_step::read::by_restore(client, org_id, &r.id).await?;
    Ok(Some(MergeRestoreView {
        status: r.status,
        conflicts: serde_json::from_str(&r.conflicts).unwrap_or_else(|_| json!([])),
        detail: r.detail,
        steps: steps
            .into_iter()
            .map(|s| MergeRestoreStepView {
                kind: s.kind,
                target_id: s.target_id,
                status: s.status,
                outcome: s.outcome,
                new_id: s.new_id,
            })
            .collect(),
        related_records_reverted: false,
        job_id,
    }))
}

/// Admin+: undo an applied merge
/// (`POST /v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/restore`).
/// Stages never-match assertions so resolution does not re-propose it,
/// undeletes the victims from the Salesforce Recycle Bin (recreating them
/// from the apply's preimage when the bin no longer has them), and reverts
/// the master's fields only where Salesforce still holds what the apply
/// wrote — anything changed since is reported as a conflict, not
/// overwritten. Records the merge reparented are NOT moved back. 409 unless
/// the preview's apply merged something; a repeat request returns the same
/// undo.
async fn restore_merge_preview(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, preview_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let apply =
        match er_entities::merge_apply::read::by_preview(&client, &org_row.id, &d.id, &preview_id)
            .await
        {
            Ok(rows) => rows.into_iter().next(),
            Err(e) => return pg_err(e),
        };
    let Some(apply) = apply else {
        return detail_err(StatusCode::NOT_FOUND, "no applied merge for this preview");
    };
    let merged_any =
        match er_entities::merge_apply_operation::read::by_apply(&client, &org_row.id, &apply.id)
            .await
        {
            Ok(ops) => ops.iter().any(|o| o.kind == "merge" && o.status == "done"),
            Err(e) => return pg_err(e),
        };
    if apply.status == "applying" || !merged_any {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "nothing to undo: the apply is {} and merged no records",
                apply.status
            ),
        );
    }
    let fingerprint =
        match er_entities::merge_preview::read::by_id(&client, &preview_id, &org_row.id, &d.id)
            .await
        {
            Ok(rows) => rows
                .into_iter()
                .next()
                .map(|p| p.fingerprint)
                .unwrap_or_default(),
            Err(e) => return pg_err(e),
        };
    let inserted = match er_entities::merge_restore::create::request(
        &client,
        &er_ids::new_v7(),
        &org_row.id,
        &d.id,
        &apply.id,
        &preview_id,
        &principal.actor,
    )
    .await
    {
        Ok(n) => n,
        Err(e) => return pg_err(e),
    };
    let mut job_id = None;
    if inserted == 1 {
        let _ = er_entities::merge_preview_journal::create::append(
            &client,
            &er_ids::new_v7(),
            &org_row.id,
            &d.id,
            &preview_id,
            Some(&apply.status),
            "restoring",
            &fingerprint,
            &principal.actor,
        )
        .await;
        match pg::enqueue(
            &client,
            &org_row.id,
            Some(d.id.as_str()),
            "merge_restore",
            0,
            None,
            None,
            principal.provenance(),
        )
        .await
        {
            Ok(job) => job_id = Some(job.id),
            Err(e) => return pg_err(e),
        }
    }
    match restore_view(&client, &org_row.id, &d.id, &apply.id, job_id).await {
        Ok(Some(v)) => (StatusCode::ACCEPTED, Json(v)).into_response(),
        Ok(None) => detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the undo was not recorded",
        ),
        Err(e) => pg_err(e),
    }
}

/// Viewer+: an applied merge's undo, its steps and conflicts
/// (`GET /v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/restore`).
async fn get_merge_restore(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, preview_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let apply =
        match er_entities::merge_apply::read::by_preview(&client, &org_row.id, &d.id, &preview_id)
            .await
        {
            Ok(rows) => rows.into_iter().next(),
            Err(e) => return pg_err(e),
        };
    let Some(apply) = apply else {
        return detail_err(StatusCode::NOT_FOUND, "this preview has no undo");
    };
    match restore_view(&client, &org_row.id, &d.id, &apply.id, None).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => detail_err(StatusCode::NOT_FOUND, "this preview has no undo"),
        Err(e) => pg_err(e),
    }
}

/// `POST …/merge-previews/apply`: the job that will apply approved previews.
#[derive(Serialize, utoipa::ToSchema)]
struct MergesApplying {
    job_id: String,
    state: String,
}

/// Admin+: apply the dataset's APPROVED merge previews to Salesforce
/// (`POST /v1/orgs/{org}/datasets/{ds}/merge-previews/apply`). Queues a
/// `merge_apply` job that acts as the connection's delegated reviewer — 409
/// when no previews are approved. Each group re-reads its members first: one
/// that changed since sync is skipped as stale and re-synced, never merged.
/// Every outcome is on the preview's history (`GET …/merge-previews/{id}`).
/// Two jobs never run at once (control tasks are serial), and each apply
/// begins at most once, so calling this twice is harmless.
async fn apply_merge_previews(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "apply merges") {
        return *r;
    }
    let ready =
        er_entities::merge_preview::read::ready_to_apply(&client, &org_row.id, &d.id, 1).await;
    let open = er_entities::merge_apply::read::open(&client, &org_row.id, &d.id, 1).await;
    match (ready, open) {
        (Ok(r), Ok(o)) if r.is_empty() && o.is_empty() => {
            return detail_err(StatusCode::CONFLICT, "no approved merge previews to apply");
        }
        (Err(e), _) | (_, Err(e)) => return pg_err(e),
        _ => {}
    }
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "merge_apply",
        0,
        None,
        None,
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(MergesApplying {
                job_id: job.id,
                state: job.state,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Viewer+: a dataset's active writeback policies
/// (`GET /v1/orgs/{org}/datasets/{ds}/writeback/policies`).
async fn list_writeback_policies(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, _, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    match pg::active_writeback_policies(&client, &d.org_id, &d.id).await {
        Ok(rows) => Json(WritebackPolicyList {
            items: rows.iter().map(WritebackPolicyView::from).collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Viewer+: a page of merge previews
/// (`GET /v1/orgs/{org}/datasets/{ds}/merge-previews`), optionally one `status`.
async fn merge_previews_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<MergePreviewsQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, _, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let limit = params
        .limit
        .as_deref()
        .and_then(|l| l.parse::<i64>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let status = params.status.unwrap_or_default();
    let after = params.cursor.unwrap_or_default();
    match er_entities::merge_preview::read::page(
        &client,
        &d.org_id,
        &d.id,
        &status,
        &after,
        limit + 1,
    )
    .await
    {
        Ok(mut rows) => {
            let more = rows.len() > usize::try_from(limit).unwrap_or(usize::MAX);
            rows.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            Json(MergePreviewPage {
                next_cursor: if more {
                    rows.last().map(|r| r.id.clone())
                } else {
                    None
                },
                items: rows.iter().map(MergePreviewSummary::from).collect(),
            })
            .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Viewer+: one merge preview in full, with its history
/// (`GET /v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}`).
async fn merge_preview_detail(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, preview_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, _, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let row = match er_entities::merge_preview::read::by_id(&client, &preview_id, &d.org_id, &d.id)
        .await
    {
        Ok(rows) => match rows.into_iter().next() {
            Some(r) => r,
            None => return detail_err(StatusCode::NOT_FOUND, "no such merge preview"),
        },
        Err(e) => return pg_err(e),
    };
    let apply = match er_entities::merge_apply::read::by_preview(&client, &d.org_id, &d.id, &row.id)
        .await
    {
        Ok(rows) => rows.into_iter().next().map(|a| MergeApplyView {
            status: a.status,
            detail: a.detail,
        }),
        Err(e) => return pg_err(e),
    };
    let history = match er_entities::merge_preview_journal::read::by_preview(
        &client, &d.org_id, &d.id, &row.id,
    )
    .await
    {
        Ok(rows) => rows
            .iter()
            .map(|j| MergePreviewEvent {
                from_status: j.from_status.clone(),
                to_status: j.to_status.clone(),
                fingerprint: j.fingerprint.clone(),
                actor: j.actor.clone(),
                at: pg::ts(&j.created_at),
            })
            .collect(),
        Err(e) => return pg_err(e),
    };
    Json(MergePreviewDetail {
        summary: MergePreviewSummary::from(&row),
        proposal: row.proposal.clone(),
        field_changes: row.field_changes.clone(),
        related_counts: row.related_counts.clone(),
        related_counts_state: row.related_counts_state.clone(),
        decided_by: row.decided_by.clone(),
        decision_reason: row.decision_reason.clone(),
        history,
        apply,
    })
    .into_response()
}

/// Steward+: approve a merge preview
/// (`POST /v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/approve`).
/// Binds exactly the proposal whose `fingerprint` is named: a stale
/// fingerprint, a decided preview, a policy revision no longer active, or a
/// connection no longer active is a 409. Approving twice is idempotent.
/// Approval writes nothing to Salesforce; applying approved merges is #995.
async fn approve_merge_preview(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, preview_id)): Path<(String, String, String)>,
    Json(body): Json<PreviewDecisionIn>,
) -> impl IntoResponse {
    decide_merge_preview(&principal, &state, &org, &ds, &preview_id, body, "approved").await
}

/// Steward+: reject a merge preview
/// (`POST /v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/reject`).
/// The same contract as approve; a rejected preview can never be approved.
async fn reject_merge_preview(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, preview_id)): Path<(String, String, String)>,
    Json(body): Json<PreviewDecisionIn>,
) -> impl IntoResponse {
    decide_merge_preview(&principal, &state, &org, &ds, &preview_id, body, "rejected").await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchDecisionItem {
    id: String,
    /// The fingerprint the reviewer saw.
    fingerprint: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchDecisionIn {
    /// `approve` or `reject`.
    decision: String,
    #[serde(default)]
    reason: Option<String>,
    /// At most 100.
    items: Vec<BatchDecisionItem>,
}

/// One item of a batch decision.
#[derive(Serialize, utoipa::ToSchema)]
struct BatchDecisionResult {
    id: String,
    /// The HTTP status the single-item route would have answered.
    status: u16,
    /// The preview's state after, when decided.
    preview_status: Option<String>,
    /// Why it was refused, when it was.
    detail: Option<String>,
}

/// The outcome of a batch decision, item by item.
#[derive(Serialize, utoipa::ToSchema)]
struct BatchDecisionOut {
    results: Vec<BatchDecisionResult>,
}

/// Steward+: approve or reject several merge previews at once
/// (`POST /v1/orgs/{org}/datasets/{ds}/merge-previews/decide`). Each item
/// goes through exactly the single-item route's checks — the fingerprint
/// the reviewer saw, the proposal still validating, its policy revision and
/// connection still live — and fails or succeeds on its own.
async fn decide_merge_previews(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<BatchDecisionIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let to_status = match body.decision.as_str() {
        "approve" => "approved",
        "reject" => "rejected",
        _ => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "decision must be approve or reject",
            );
        }
    };
    if body.items.is_empty() || body.items.len() > 100 {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "items must hold 1 to 100 previews",
        );
    }
    let mut results = Vec::with_capacity(body.items.len());
    for item in body.items {
        let resp = decide_merge_preview(
            &principal,
            &state,
            &org,
            &ds,
            &item.id,
            PreviewDecisionIn {
                fingerprint: item.fingerprint,
                reason: body.reason.clone(),
            },
            to_status,
        )
        .await;
        let status = resp.status().as_u16();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
            .await
            .unwrap_or_default();
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        results.push(BatchDecisionResult {
            id: item.id,
            status,
            preview_status: v.get("status").and_then(Value::as_str).map(str::to_string),
            detail: v.get("detail").and_then(Value::as_str).map(str::to_string),
        });
    }
    Json(BatchDecisionOut { results }).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoApprovalIn {
    connection_id: String,
    /// `Lead`, `Contact` or `Account`.
    object: String,
    /// false turns the rule off (a new revision that approves nothing).
    enabled: bool,
    /// The lowest group score approved, 0–1.
    min_score: f64,
    /// The largest group approved, master included; at least 2.
    max_members: i64,
}

/// An auto-approval rule revision.
#[derive(Serialize, utoipa::ToSchema)]
struct AutoApprovalView {
    /// The revision; auto-approved previews name it as `policy:<id>`.
    id: String,
    connection_id: String,
    object: String,
    enabled: bool,
    min_score: f64,
    max_members: i64,
    created_by: String,
    /// RFC 3339.
    created_at: String,
}

impl From<&er_entities::merge_auto_approval::MergeAutoApproval> for AutoApprovalView {
    fn from(r: &er_entities::merge_auto_approval::MergeAutoApproval) -> Self {
        Self {
            id: r.id.clone(),
            connection_id: r.salesforce_connection_id.clone(),
            object: r.object.clone(),
            enabled: r.enabled,
            min_score: r.min_score,
            max_members: r.max_members,
            created_by: r.created_by.clone(),
            created_at: pg::ts(&r.created_at),
        }
    }
}

/// The rules in force.
#[derive(Serialize, utoipa::ToSchema)]
struct AutoApprovalList {
    items: Vec<AutoApprovalView>,
}

/// Admin+: set the auto-approval rule for one connection's object
/// (`PUT /v1/orgs/{org}/datasets/{ds}/writeback/auto-approval`). A preview
/// whose score is at least `min_score` and whose group is at most
/// `max_members` is approved as it is published, attributed to this
/// revision. The rule only decides previews published after it: previews
/// already stored keep their state, and a preview with no score evidence is
/// never auto-approved. Append-only; `enabled: false` turns it off.
async fn put_auto_approval(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<AutoApprovalIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    if !["Lead", "Contact", "Account"].contains(&body.object.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "object must be Lead, Contact or Account",
        );
    }
    if !(0.0..=1.0).contains(&body.min_score) || body.max_members < 2 {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "min_score must be within 0–1 and max_members at least 2",
        );
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    match pg::list_salesforce_connections(&client, &org_row.id).await {
        Ok(conns) if conns.iter().any(|c| c.id == body.connection_id && c.active) => {}
        Ok(_) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "no active connection with that id in this org",
            );
        }
        Err(e) => return pg_err(e),
    }
    match er_entities::merge_auto_approval::create::append(
        &client,
        &er_ids::new_v7(),
        &org_row.id,
        &d.id,
        &body.connection_id,
        &body.object,
        body.enabled,
        body.min_score,
        body.max_members,
        &principal.actor,
    )
    .await
    {
        Ok(rows) => match rows.first() {
            Some(r) => {
                let _ = pg::audit(
                    &client,
                    &principal.actor,
                    Some(&org),
                    None,
                    "writeback.auto_approval.set",
                    &json!({ "rule": r.id, "connection_id": r.salesforce_connection_id, "object": r.object, "enabled": r.enabled, "min_score": r.min_score, "max_members": r.max_members }),
                )
                .await;
                Json(AutoApprovalView::from(r)).into_response()
            }
            None => detail_err(StatusCode::INTERNAL_SERVER_ERROR, "the rule was not stored"),
        },
        Err(e) => pg_err(e),
    }
}

/// Viewer+: the auto-approval rules in force
/// (`GET /v1/orgs/{org}/datasets/{ds}/writeback/auto-approval`).
async fn list_auto_approval(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    match er_entities::merge_auto_approval::read::active(&client, &org_row.id, &d.id).await {
        Ok(rows) => Json(AutoApprovalList {
            items: rows.iter().map(AutoApprovalView::from).collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpsertPolicyIn {
    connection_id: String,
    /// `Lead`, `Contact` or `Account`.
    object: String,
    /// The Salesforce External ID field the upsert is keyed by; it carries
    /// the entity id.
    external_id_field: String,
    /// Golden attribute → provider field.
    field_mapping: std::collections::BTreeMap<String, String>,
    /// Provider fields an upsert may write.
    writeback_allowlist: Vec<String>,
    /// Delivery sources (e.g. an import's) whose records may be upserted.
    sources: Vec<String>,
}

/// An upsert policy revision.
#[derive(Serialize, utoipa::ToSchema)]
struct UpsertPolicyView {
    /// The revision an upsert preview binds.
    id: String,
    connection_id: String,
    object: String,
    external_id_field: String,
    #[schema(value_type = Object)]
    field_mapping: Value,
    #[schema(value_type = Vec<String>)]
    writeback_allowlist: Value,
    #[schema(value_type = Vec<String>)]
    sources: Value,
    created_by: String,
    /// RFC 3339.
    created_at: String,
}

impl From<&er_entities::upsert_policy::UpsertPolicy> for UpsertPolicyView {
    fn from(p: &er_entities::upsert_policy::UpsertPolicy) -> Self {
        Self {
            id: p.id.clone(),
            connection_id: p.salesforce_connection_id.clone(),
            object: p.object.clone(),
            external_id_field: p.external_id_field.clone(),
            field_mapping: p.field_mapping.clone(),
            writeback_allowlist: p.writeback_allowlist.clone(),
            sources: p.sources.clone(),
            created_by: p.created_by.clone(),
            created_at: pg::ts(&p.created_at),
        }
    }
}

/// The upsert policies in force.
#[derive(Serialize, utoipa::ToSchema)]
struct UpsertPolicyList {
    items: Vec<UpsertPolicyView>,
}

fn sf_field_name(f: &str) -> bool {
    !f.is_empty() && f.len() <= 80 && f.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Admin+: set the upsert policy for one connection's object
/// (`PUT /v1/orgs/{org}/datasets/{ds}/writeback/upsert-policies`). Entities
/// with a member from one of `sources` and none already in that object are
/// proposed as upserts keyed by `external_id_field` (which carries the entity
/// id) at the next preview generation. Append-only.
async fn put_upsert_policy(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<UpsertPolicyIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    if !["Lead", "Contact", "Account"].contains(&body.object.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "object must be Lead, Contact or Account",
        );
    }
    if !sf_field_name(&body.external_id_field)
        || body
            .writeback_allowlist
            .iter()
            .any(|f| !sf_field_name(f) || f == "Id")
        || body.field_mapping.values().any(|f| !sf_field_name(f))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "field names must be Salesforce API names, and Id is never written",
        );
    }
    if let Some(attr) = body.field_mapping.keys().find(|a| {
        !crate::preview_job::golden_columns_for_object(&body.object).contains(&a.as_str())
    }) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{attr:?} is not a golden record attribute"),
        );
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    match pg::list_salesforce_connections(&client, &org_row.id).await {
        Ok(conns) if conns.iter().any(|c| c.id == body.connection_id && c.active) => {}
        Ok(_) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "no active connection with that id in this org",
            );
        }
        Err(e) => return pg_err(e),
    }
    match er_entities::upsert_policy::create::append(
        &client,
        &er_ids::new_v7(),
        &org_row.id,
        &d.id,
        &body.connection_id,
        &body.object,
        &body.external_id_field,
        &json!(body.field_mapping),
        &json!(body.writeback_allowlist),
        &json!(body.sources),
        &principal.actor,
    )
    .await
    {
        Ok(rows) => match rows.first() {
            Some(p) => Json(UpsertPolicyView::from(p)).into_response(),
            None => detail_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the policy was not stored",
            ),
        },
        Err(e) => pg_err(e),
    }
}

/// Viewer+: the upsert policies in force
/// (`GET /v1/orgs/{org}/datasets/{ds}/writeback/upsert-policies`).
async fn list_upsert_policies(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    match er_entities::upsert_policy::read::active(&client, &org_row.id, &d.id).await {
        Ok(rows) => Json(UpsertPolicyList {
            items: rows.iter().map(UpsertPolicyView::from).collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// A proposed upsert.
#[derive(Serialize, utoipa::ToSchema)]
struct UpsertPreviewView {
    id: String,
    connection_id: String,
    object: String,
    entity_id: String,
    external_id_field: String,
    external_id_value: String,
    /// Provider field → value to write.
    #[schema(value_type = Object)]
    fields: Value,
    /// Name it to approve or reject.
    fingerprint: String,
    /// `planned`, `approved`, `rejected` or `superseded`.
    status: String,
    decided_by: Option<String>,
    /// The upsert policy revision it was built under.
    policy_revision: String,
    /// The apply, once begun: `applying`, `created`, `updated`, `failed` or `skipped_stale`.
    apply_status: Option<String>,
    /// The Salesforce id written, once applied.
    sf_record_id: Option<String>,
    apply_detail: Option<String>,
    /// RFC 3339.
    created_at: String,
}

fn upsert_view(
    p: &er_entities::upsert_preview::UpsertPreview,
    a: Option<&er_entities::upsert_apply::UpsertApply>,
) -> UpsertPreviewView {
    UpsertPreviewView {
        id: p.id.clone(),
        connection_id: p.salesforce_connection_id.clone(),
        object: p.object.clone(),
        entity_id: p.entity_id.clone(),
        external_id_field: p.external_id_field.clone(),
        external_id_value: p.external_id_value.clone(),
        fields: p.fields.clone(),
        fingerprint: p.fingerprint.clone(),
        status: p.status.clone(),
        decided_by: p.decided_by.clone(),
        policy_revision: p.upsert_policy_id.clone(),
        apply_status: a.map(|a| a.status.clone()),
        sf_record_id: a.and_then(|a| a.sf_record_id.clone()),
        apply_detail: a.and_then(|a| a.detail.clone()),
        created_at: pg::ts(&p.created_at),
    }
}

/// A page of upsert previews.
#[derive(Serialize, utoipa::ToSchema)]
struct UpsertPreviewPage {
    items: Vec<UpsertPreviewView>,
    /// Pass as `cursor` for the next page; null on the last.
    next_cursor: Option<String>,
}

/// Viewer+: a dataset's upsert previews
/// (`GET /v1/orgs/{org}/datasets/{ds}/upsert-previews`), optionally one
/// `status`, keyset-paged by `cursor`.
async fn list_upsert_previews(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<MergePreviewsQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let limit = params
        .limit
        .as_deref()
        .and_then(|l| l.parse::<i64>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let rows = match er_entities::upsert_preview::read::page(
        &client,
        &org_row.id,
        &d.id,
        params.status.as_deref().unwrap_or(""),
        params.cursor.as_deref().unwrap_or(""),
        limit + 1,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => return pg_err(e),
    };
    let more = rows.len() > usize::try_from(limit).unwrap_or(usize::MAX);
    let rows: Vec<_> = rows
        .into_iter()
        .take(usize::try_from(limit).unwrap_or(usize::MAX))
        .collect();
    let mut items = Vec::with_capacity(rows.len());
    for p in &rows {
        let a =
            match er_entities::upsert_apply::read::by_preview(&client, &org_row.id, &d.id, &p.id)
                .await
            {
                Ok(a) => a.into_iter().next(),
                Err(e) => return pg_err(e),
            };
        items.push(upsert_view(p, a.as_ref()));
    }
    Json(UpsertPreviewPage {
        next_cursor: if more {
            rows.last().map(|p| p.id.clone())
        } else {
            None
        },
        items,
    })
    .into_response()
}

/// Steward+: approve or reject upserts
/// (`POST /v1/orgs/{org}/datasets/{ds}/upsert-previews/decide`), up to 100,
/// each naming the fingerprint the reviewer saw and refused on its own if the
/// preview changed or its policy revision is no longer in force.
async fn decide_upsert_previews(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<BatchDecisionIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let to_status = match body.decision.as_str() {
        "approve" => "approved",
        "reject" => "rejected",
        _ => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "decision must be approve or reject",
            );
        }
    };
    if body.items.is_empty() || body.items.len() > 100 {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "items must hold 1 to 100 previews",
        );
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let live: Vec<String> =
        match er_entities::upsert_policy::read::active(&client, &org_row.id, &d.id).await {
            Ok(p) => p.into_iter().map(|p| p.id).collect(),
            Err(e) => return pg_err(e),
        };
    let mut results = Vec::with_capacity(body.items.len());
    for item in body.items {
        let row =
            match er_entities::upsert_preview::read::by_id(&client, &item.id, &org_row.id, &d.id)
                .await
            {
                Ok(r) => r.into_iter().next(),
                Err(e) => return pg_err(e),
            };
        let refuse = |status: u16, detail: &str| BatchDecisionResult {
            id: item.id.clone(),
            status,
            preview_status: None,
            detail: Some(detail.to_string()),
        };
        let Some(row) = row else {
            results.push(refuse(404, "no such upsert preview"));
            continue;
        };
        if row.fingerprint != item.fingerprint {
            results.push(refuse(409, "the preview changed since you saw it"));
            continue;
        }
        if to_status == "approved" && !live.contains(&row.upsert_policy_id) {
            results.push(refuse(
                409,
                "the upsert policy this preview was built under has been replaced; regenerate",
            ));
            continue;
        }
        match er_entities::upsert_preview::update::decide(
            &client,
            to_status,
            &principal.actor,
            body.reason.as_deref(),
            &row.id,
            &org_row.id,
            &d.id,
            &row.fingerprint,
        )
        .await
        {
            Ok(moved) if !moved.is_empty() => results.push(BatchDecisionResult {
                id: row.id.clone(),
                status: 200,
                preview_status: Some(to_status.to_string()),
                detail: None,
            }),
            Ok(_) => results.push(refuse(409, &format!("the preview is {}", row.status))),
            Err(e) => return pg_err(e),
        }
    }
    Json(BatchDecisionOut { results }).into_response()
}

/// Admin+: apply the dataset's approved upserts to Salesforce
/// (`POST /v1/orgs/{org}/datasets/{ds}/upsert-previews/apply`). Queues an
/// `upsert_apply` job acting as the connection's delegated reviewer; 409 when
/// nothing is approved. A record modified after its proposal is skipped as
/// stale; a created record is asserted to its entity so the next extraction
/// converges on it.
async fn apply_upsert_previews(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "apply upserts") {
        return *r;
    }
    let ready =
        er_entities::upsert_preview::read::ready_to_apply(&client, &org_row.id, &d.id, 1).await;
    let open = er_entities::upsert_apply::read::open(&client, &org_row.id, &d.id, 1).await;
    match (ready, open) {
        (Ok(r), Ok(o)) if r.is_empty() && o.is_empty() => {
            return detail_err(StatusCode::CONFLICT, "no approved upserts to apply");
        }
        (Err(e), _) | (_, Err(e)) => return pg_err(e),
        _ => {}
    }
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "upsert_apply",
        0,
        None,
        None,
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(MergesApplying {
                job_id: job.id,
                state: job.state,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// A proposed Lead conversion.
#[derive(Serialize, utoipa::ToSchema)]
struct LeadConversionView {
    id: String,
    connection_id: String,
    entity_id: String,
    /// The Lead's Salesforce id and record key.
    lead_external_id: String,
    lead_record_key: String,
    /// The Contact it converts into.
    contact_external_id: String,
    contact_record_key: String,
    /// Name it to approve or reject.
    fingerprint: String,
    /// `planned`, `approved`, `rejected` or `superseded`.
    status: String,
    decided_by: Option<String>,
    /// The apply, once begun: `applying`, `converted`, `converted_externally`,
    /// `failed` or `skipped_stale`.
    apply_status: Option<String>,
    /// The Account the Lead converted into.
    account_id: Option<String>,
    apply_detail: Option<String>,
    /// RFC 3339.
    created_at: String,
}

/// A page of Lead conversion proposals.
#[derive(Serialize, utoipa::ToSchema)]
struct LeadConversionPage {
    items: Vec<LeadConversionView>,
    /// Pass as `cursor` for the next page; null on the last.
    next_cursor: Option<String>,
}

/// Viewer+: a dataset's Lead conversion proposals
/// (`GET /v1/orgs/{org}/datasets/{ds}/lead-conversions`): a duplicate Lead
/// and the existing Contact it resolved with. Conversion is not reversible
/// in Salesforce.
async fn list_lead_conversions(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<MergePreviewsQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let limit = params
        .limit
        .as_deref()
        .and_then(|l| l.parse::<i64>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let rows = match er_entities::lead_conversion::read::page(
        &client,
        &org_row.id,
        &d.id,
        params.status.as_deref().unwrap_or(""),
        params.cursor.as_deref().unwrap_or(""),
        limit + 1,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => return pg_err(e),
    };
    let cap = usize::try_from(limit).unwrap_or(usize::MAX);
    let more = rows.len() > cap;
    let rows: Vec<_> = rows.into_iter().take(cap).collect();
    let mut items = Vec::with_capacity(rows.len());
    for p in &rows {
        let a = match er_entities::lead_conversion_apply::read::by_conversion(
            &client,
            &org_row.id,
            &d.id,
            &p.id,
        )
        .await
        {
            Ok(a) => a.into_iter().next(),
            Err(e) => return pg_err(e),
        };
        items.push(LeadConversionView {
            id: p.id.clone(),
            connection_id: p.salesforce_connection_id.clone(),
            entity_id: p.entity_id.clone(),
            lead_external_id: p.lead_external_id.clone(),
            lead_record_key: p.lead_record_key.clone(),
            contact_external_id: p.contact_external_id.clone(),
            contact_record_key: p.contact_record_key.clone(),
            fingerprint: p.fingerprint.clone(),
            status: p.status.clone(),
            decided_by: p.decided_by.clone(),
            apply_status: a.as_ref().map(|a| a.status.clone()),
            account_id: a.as_ref().and_then(|a| a.account_id.clone()),
            apply_detail: a.as_ref().and_then(|a| a.detail.clone()),
            created_at: pg::ts(&p.created_at),
        });
    }
    Json(LeadConversionPage {
        next_cursor: if more {
            rows.last().map(|p| p.id.clone())
        } else {
            None
        },
        items,
    })
    .into_response()
}

/// Steward+: approve or reject Lead conversions
/// (`POST /v1/orgs/{org}/datasets/{ds}/lead-conversions/decide`), up to 100,
/// each naming the fingerprint the reviewer saw; an approval is refused when
/// either object's writeback policy revision is no longer in force.
async fn decide_lead_conversions(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<BatchDecisionIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let to_status = match body.decision.as_str() {
        "approve" => "approved",
        "reject" => "rejected",
        _ => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "decision must be approve or reject",
            );
        }
    };
    if body.items.is_empty() || body.items.len() > 100 {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "items must hold 1 to 100 proposals",
        );
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let live: Vec<String> = match pg::active_writeback_policies(&client, &org_row.id, &d.id).await {
        Ok(p) => p.into_iter().map(|p| p.id).collect(),
        Err(e) => return pg_err(e),
    };
    let mut results = Vec::with_capacity(body.items.len());
    for item in body.items {
        let refuse = |status: u16, detail: &str| BatchDecisionResult {
            id: item.id.clone(),
            status,
            preview_status: None,
            detail: Some(detail.to_string()),
        };
        let row =
            match er_entities::lead_conversion::read::by_id(&client, &item.id, &org_row.id, &d.id)
                .await
            {
                Ok(r) => r.into_iter().next(),
                Err(e) => return pg_err(e),
            };
        let Some(row) = row else {
            results.push(refuse(404, "no such lead conversion"));
            continue;
        };
        if row.fingerprint != item.fingerprint {
            results.push(refuse(409, "the proposal changed since you saw it"));
            continue;
        }
        if to_status == "approved"
            && !(live.contains(&row.lead_writeback_policy_id)
                && live.contains(&row.contact_writeback_policy_id))
        {
            results.push(refuse(
                409,
                "a writeback policy this proposal was built under has been replaced; regenerate",
            ));
            continue;
        }
        match er_entities::lead_conversion::update::decide(
            &client,
            to_status,
            &principal.actor,
            body.reason.as_deref(),
            &row.id,
            &org_row.id,
            &d.id,
            &row.fingerprint,
        )
        .await
        {
            Ok(moved) if !moved.is_empty() => results.push(BatchDecisionResult {
                id: row.id.clone(),
                status: 200,
                preview_status: Some(to_status.to_string()),
                detail: None,
            }),
            Ok(_) => results.push(refuse(409, &format!("the proposal is {}", row.status))),
            Err(e) => return pg_err(e),
        }
    }
    Json(BatchDecisionOut { results }).into_response()
}

/// Admin+: convert the dataset's approved Leads in Salesforce
/// (`POST /v1/orgs/{org}/datasets/{ds}/lead-conversions/apply`). Queues a
/// `lead_convert` job acting as the connection's delegated reviewer; 409
/// when nothing is approved. Both records are re-read first; a stale one is
/// skipped, a Lead already converted into the same Contact is recorded, and
/// conversion — which Salesforce cannot undo — is never retried blind.
async fn apply_lead_conversions(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let (client, org_row, d) = match upload_scope_any(&state, &org, &ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "convert leads") {
        return *r;
    }
    let ready =
        er_entities::lead_conversion::read::ready_to_apply(&client, &org_row.id, &d.id, 1).await;
    let open = er_entities::lead_conversion_apply::read::open(&client, &org_row.id, &d.id, 1).await;
    match (ready, open) {
        (Ok(r), Ok(o)) if r.is_empty() && o.is_empty() => {
            return detail_err(
                StatusCode::CONFLICT,
                "no approved lead conversions to apply",
            );
        }
        (Err(e), _) | (_, Err(e)) => return pg_err(e),
        _ => {}
    }
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "lead_convert",
        0,
        None,
        None,
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(MergesApplying {
                job_id: job.id,
                state: job.state,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

async fn decide_merge_preview(
    principal: &Principal,
    state: &AppState,
    org: &str,
    ds: &str,
    preview_id: &str,
    body: PreviewDecisionIn,
    to_status: &str,
) -> axum::response::Response {
    if let Err(e) = guard(principal, org, Role::Steward) {
        return e.into_response();
    }
    let (mut client, _, d) = match upload_scope_any(state, org, ds).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let row = match er_entities::merge_preview::read::by_id(&client, preview_id, &d.org_id, &d.id)
        .await
    {
        Ok(rows) => match rows.into_iter().next() {
            Some(r) => r,
            None => return detail_err(StatusCode::NOT_FOUND, "no such merge preview"),
        },
        Err(e) => return pg_err(e),
    };
    if to_status == "approved" && row.status == "planned" {
        // The stored bytes must still rebuild to the fingerprint the caller
        // saw, under a policy revision and connection that are still live.
        match writeback::PersistedProposalV1::restore(&row.proposal) {
            Ok(p) if p.fingerprint() == row.fingerprint => {}
            _ => {
                return detail_err(
                    StatusCode::CONFLICT,
                    "the stored proposal no longer validates; regenerate previews",
                );
            }
        }
        match pg::active_writeback_policies(&client, &d.org_id, &d.id).await {
            Ok(active) if active.iter().any(|p| p.id == row.writeback_policy_id) => {}
            Ok(_) => {
                return detail_err(
                    StatusCode::CONFLICT,
                    "the writeback policy this preview was built under has been replaced; regenerate previews",
                );
            }
            Err(e) => return pg_err(e),
        }
        match pg::list_salesforce_connections(&client, &d.org_id).await {
            Ok(conns)
                if conns
                    .iter()
                    .any(|c| c.id == row.salesforce_connection_id && c.active) => {}
            Ok(_) => {
                return detail_err(
                    StatusCode::CONFLICT,
                    "the preview's connection is no longer active",
                );
            }
            Err(e) => return pg_err(e),
        }
    }
    match pg::decide_preview(
        &mut client,
        &d.org_id,
        &d.id,
        preview_id,
        &body.fingerprint,
        to_status,
        &principal.actor,
        body.reason.as_deref(),
    )
    .await
    {
        Ok(pg::Decision::Decided(r) | pg::Decision::AlreadyDecided(r)) => {
            Json(MergePreviewSummary::from(&r)).into_response()
        }
        Ok(pg::Decision::StaleFingerprint) => detail_err(
            StatusCode::CONFLICT,
            "fingerprint does not match the preview; re-read it before deciding",
        ),
        Ok(pg::Decision::NotPlanned(status)) => {
            detail_err(StatusCode::CONFLICT, format!("the preview is {status}"))
        }
        Ok(pg::Decision::NotFound) => detail_err(StatusCode::NOT_FOUND, "no such merge preview"),
        Err(e) => pg_err(e),
    }
}

/// The org and dataset a dataset-scoped Postgres read is for.
async fn upload_scope_any(
    state: &AppState,
    org: &str,
    ds: &str,
) -> Result<(tokio_postgres::Client, pg::OrgDetail, pg::DatasetDetail), Box<axum::response::Response>>
{
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "requires Postgres",
        )));
    };
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    let d = dataset_or_404(&client, &org_row, ds).await?;
    Ok((client, org_row, d))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WritebackAuthorizeIn {
    /// Where Salesforce returns the reviewer; must be one the deployment allows.
    redirect_uri: String,
    /// Whether queued or policy-driven writeback may use the grant without a
    /// human present. Off unless asked for.
    #[serde(default)]
    allow_automatic: bool,
}

/// A started delegated authorization.
#[derive(Serialize, utoipa::ToSchema)]
struct WritebackAuthorizationStarted {
    /// Send the reviewer here; Salesforce returns them to `redirect_uri` with
    /// `code` and `state`.
    authorize_url: String,
    /// RFC 3339; complete before this.
    expires_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WritebackAuthorizeComplete {
    state: String,
    code: String,
}

/// A connection's delegated authorization, without its tokens.
#[derive(Serialize, utoipa::ToSchema)]
struct WritebackAuthorizationView {
    /// `active` or `revoked`.
    status: String,
    sf_org_id: String,
    /// The Salesforce user writeback acts as.
    sf_user_id: String,
    sf_username: Option<String>,
    scopes: String,
    allow_automatic: bool,
    authorized_by: String,
    /// `consent_withdrawn`, `replaced` or `requested`.
    revoked_reason: Option<String>,
    /// RFC 3339.
    revoked_at: Option<String>,
    /// RFC 3339.
    created_at: String,
}

async fn authorization_view(
    client: &tokio_postgres::Client,
    org_id: &str,
    connection_id: &str,
) -> Result<Option<WritebackAuthorizationView>, tokio_postgres::Error> {
    Ok(
        er_entities::salesforce_delegated_grant::read::latest(client, org_id, connection_id)
            .await?
            .into_iter()
            .next()
            .map(|g| WritebackAuthorizationView {
                status: g.status,
                sf_org_id: g.sf_org_id,
                sf_user_id: g.sf_user_id,
                sf_username: g.sf_username,
                scopes: g.scopes,
                allow_automatic: g.allow_automatic,
                authorized_by: g.authorized_by,
                revoked_reason: g.revoked_reason,
                revoked_at: g.revoked_at.as_ref().map(pg::ts),
                created_at: pg::ts(&g.created_at),
            }),
    )
}

/// The org row and the org's active connection, or the 404 for either.
async fn org_connection(
    state: &AppState,
    org: &str,
    connection_id: &str,
) -> Result<
    (
        tokio_postgres::Client,
        pg::OrgDetail,
        er_entities::salesforce_connection::SalesforceConnection,
    ),
    Box<axum::response::Response>,
> {
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "requires Postgres",
        )));
    };
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    match pg::salesforce_connection_credential(&client, &org_row.id, connection_id).await {
        Ok(Some(c)) if c.active => Ok((client, org_row, c)),
        Ok(_) => Err(Box::new(detail_err(
            StatusCode::NOT_FOUND,
            "no such connection",
        ))),
        Err(e) => Err(Box::new(pg_err(e))),
    }
}

/// Admin+: start delegating Salesforce writeback to a reviewing user
/// (`POST /v1/orgs/{org}/connections/{connection_id}/writeback-authorization`).
/// Returns the Salesforce consent URL (OAuth web-server flow with PKCE and a
/// single-use `state`, valid ten minutes). The SAME principal completes it.
/// 503 when the deployment allows no redirect URI.
async fn start_writeback_authorization(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
    Json(body): Json<WritebackAuthorizeIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    if state.sf_redirect_uris.is_empty() {
        return detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "delegated Salesforce authorization is not configured (ER_SF_OAUTH_REDIRECT_URIS)",
        );
    }
    if !state.sf_redirect_uris.contains(&body.redirect_uri) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "redirect_uri is not one this deployment allows",
        );
    }
    let (client, org_row, conn) = match org_connection(&state, &org, &connection_id).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    if let Err(rejection) = urlguard::check(&conn.instance_url, urlguard::Egress::Guarded).await {
        return detail_err(
            StatusCode::CONFLICT,
            format!("the connection's instance URL is refused: {rejection}"),
        );
    }
    let (state_value, state_sha) = sf_oauth::new_state();
    let (verifier, challenge) = sf_oauth::pkce();
    let expires = chrono::Utc::now() + chrono::Duration::seconds(sf_oauth::STATE_TTL_SECS);
    let url = match sf_oauth::authorize_url(
        &conn.instance_url,
        &conn.client_id,
        &body.redirect_uri,
        &state_value,
        &challenge,
    ) {
        Ok(u) => u,
        Err(e) => return detail_err(StatusCode::CONFLICT, e.to_string()),
    };
    if let Err(e) = er_entities::salesforce_oauth_state::create::start(
        &client,
        &er_ids::new_v7(),
        &org_row.id,
        &connection_id,
        &state_sha,
        &verifier,
        &body.redirect_uri,
        body.allow_automatic,
        &principal.actor,
        expires,
    )
    .await
    {
        return pg_err(e);
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "salesforce.authorize.start",
        &json!({ "connection_id": connection_id, "allow_automatic": body.allow_automatic }),
    )
    .await;
    (
        StatusCode::CREATED,
        Json(WritebackAuthorizationStarted {
            authorize_url: url,
            expires_at: pg::ts(&expires),
        }),
    )
        .into_response()
}

/// Admin+: finish a delegated authorization
/// (`POST /v1/orgs/{org}/connections/{connection_id}/writeback-authorization/complete`)
/// with the `state` and `code` Salesforce returned. The state must be this
/// org's, this connection's, unexpired, unused and started by the same
/// principal; any mismatch is one 409 that does not say which. The code is
/// exchanged with the PKCE verifier, the identity is bound (org and user), and
/// any previous grant for the connection is revoked as `replaced`. Tokens are
/// never returned.
async fn complete_writeback_authorization(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
    Json(body): Json<WritebackAuthorizeComplete>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let (client, org_row, conn) = match org_connection(&state, &org, &connection_id).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let started = match er_entities::salesforce_oauth_state::update::consume(
        &client,
        &sf_oauth::state_hash(&body.state),
        &org_row.id,
        &connection_id,
        &principal.actor,
    )
    .await
    {
        Ok(rows) => match rows.into_iter().next() {
            Some(s) => s,
            None => {
                return detail_err(
                    StatusCode::CONFLICT,
                    "this authorization is unknown, expired, already used or not yours; start again",
                );
            }
        },
        Err(e) => return pg_err(e),
    };
    let tokens = match sf_oauth::exchange_code(
        &conn.instance_url,
        &conn.client_id,
        &conn.client_secret,
        &body.code,
        &started.code_verifier,
        &started.redirect_uri,
        urlguard::Egress::Guarded,
    )
    .await
    {
        Ok(t) => t,
        Err(sf_oauth::OAuthError::Transient(m)) => {
            return detail_err(
                StatusCode::BAD_GATEWAY,
                format!("Salesforce is unreachable ({m}); start again"),
            );
        }
        Err(e) => return detail_err(StatusCode::CONFLICT, e.to_string()),
    };
    let Some(refresh_token) = tokens.refresh_token.clone() else {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Salesforce returned no refresh token; the connected app must grant the refresh_token scope",
        );
    };
    let who = match sf_oauth::identity(&tokens, urlguard::Egress::Guarded).await {
        Ok(w) => w,
        Err(e) => return detail_err(StatusCode::CONFLICT, e.to_string()),
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    if let Err(e) = er_entities::salesforce_delegated_grant::update::revoke(
        &client,
        "replaced",
        &org_row.id,
        &connection_id,
    )
    .await
    {
        return pg_err(e);
    }
    if let Err(e) = er_entities::salesforce_delegated_grant::create::grant(
        &client,
        &er_ids::new_v7(),
        &org_row.id,
        &connection_id,
        &who.org_id,
        &who.user_id,
        who.username.as_deref(),
        &refresh_token,
        &tokens.scope,
        started.allow_automatic,
        &principal.actor,
    )
    .await
    {
        return pg_err(e);
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "salesforce.authorize.complete",
        &json!({ "connection_id": connection_id, "sf_user_id": who.user_id, "allow_automatic": started.allow_automatic }),
    )
    .await;
    match authorization_view(&client, &org_row.id, &connection_id).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => detail_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the grant was not stored",
        ),
        Err(e) => pg_err(e),
    }
}

/// Viewer+: a connection's delegated writeback authorization, without tokens
/// (`GET /v1/orgs/{org}/connections/{connection_id}/writeback-authorization`).
async fn get_writeback_authorization(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let (client, org_row, _) = match org_connection(&state, &org, &connection_id).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    match authorization_view(&client, &org_row.id, &connection_id).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => detail_err(
            StatusCode::NOT_FOUND,
            "this connection has no writeback authorization",
        ),
        Err(e) => pg_err(e),
    }
}

/// Admin+: revoke a connection's delegated writeback authorization
/// (`DELETE /v1/orgs/{org}/connections/{connection_id}/writeback-authorization`).
/// Revoked here at once; Salesforce is asked to revoke the token too, best
/// effort. Idempotent.
async fn revoke_writeback_authorization(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let (client, org_row, conn) = match org_connection(&state, &org, &connection_id).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let revoked = match er_entities::salesforce_delegated_grant::update::revoke(
        &client,
        "requested",
        &org_row.id,
        &connection_id,
    )
    .await
    {
        Ok(rows) => rows,
        Err(e) => return pg_err(e),
    };
    for grant in &revoked {
        if let Err(e) = sf_oauth::revoke(
            &conn.instance_url,
            &grant.refresh_token,
            urlguard::Egress::Guarded,
        )
        .await
        {
            tracing::warn!(error = %e, "Salesforce did not confirm the token revocation; it is revoked here");
        }
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "salesforce.authorize.revoke",
        &json!({ "connection_id": connection_id }),
    )
    .await;
    match authorization_view(&client, &org_row.id, &connection_id).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => detail_err(
            StatusCode::NOT_FOUND,
            "this connection has no writeback authorization",
        ),
        Err(e) => pg_err(e),
    }
}

/// The query parameters of `imports_list`.
#[derive(Debug, Clone, Default, Deserialize)]
struct ImportsListQuery {
    /// The opaque `next_cursor` of the previous page; omit for the first page.
    cursor: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// The source system.
    source: Option<String>,
}

/// Viewer+: ingest-batch receipts (`GET /v1/orgs/{org}/datasets/{ds}/imports`), optional
/// `?source` filter.
async fn imports_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<ImportsListQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let (snapshot, after) = match page_or_err(session, params.cursor.as_deref()) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let limit = read::parse_limit(params.limit.as_deref());
        page_envelope(read::imports_list(
            session,
            snapshot,
            params.source.as_deref(),
            after.as_deref(),
            limit,
        ))
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// The query parameters of `imports_recent`.
#[derive(Debug, Clone, Default, Deserialize)]
struct ImportsRecentQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// The source system.
    source: Option<String>,
}

/// Viewer+: the most recent ingest-batch receipts
/// (`GET /v1/orgs/{org}/datasets/{ds}/imports/recent`), newest first, a bare array — the
/// shape `runs_list` already uses for the same kind of latest-activity read.
///
/// Separate from `imports_list` rather than a flag on it, because that endpoint
/// is a forward keyset cursor (`id > $after` ascending) and a descending page
/// under `after` semantics has no coherent meaning. The receipts panel read the
/// cursor endpoint with `?limit=20` and therefore rendered the *oldest* 20
/// deliveries; past 20 ingest batches a tenant could never see a new source
/// land on the page that exists to tell them whether it did.
async fn imports_recent(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<ImportsRecentQuery>,
) -> impl IntoResponse {
    match recent_import_receipts(&principal, &state, &org, &ds, params).await {
        Ok(items) => Json::<Vec<read::ImportReceipt>>(items).into_response(),
        Err(response) => *response,
    }
}

async fn recent_import_receipts(
    principal: &Principal,
    state: &AppState,
    org: &str,
    ds: &str,
    params: ImportsRecentQuery,
) -> Result<Vec<read::ImportReceipt>, Box<axum::response::Response>> {
    guard(principal, org, Role::Viewer).map_err(|error| Box::new(error.into_response()))?;
    let dataset = dataset_for_lake(state, org, ds).await?;
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = read::latest_snapshot(session).map_err(|error| {
            Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake: {error}"),
            ))
        })?;
        let limit = read::parse_limit(params.limit.as_deref());
        read::imports_recent(session, snapshot, params.source.as_deref(), limit).map_err(|error| {
            Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake read: {error}"),
            ))
        })
    })
    .await?
}

/// Viewer+: this tenant's auto-ingest state
/// (`GET /v1/orgs/{org}/datasets/{ds}/s3-ingest`) — the watched prefix, and per source what
/// was last read from it.
///
/// Exists because auto-ingest is the one delivery path with no request to look
/// at. An upload has an HTTP response and a push has a status code; a dropped
/// object has only whatever the dispatcher logged, which a tenant cannot read.
/// Without this, "I put the file in the bucket" and "nothing happened" are
/// indistinguishable from the outside — the same gap the delivery-receipts
/// panel closed for uploads.
///
/// A Postgres read, not a lake read: the cursor is control-plane state. So this
/// answers even for a tenant whose lake will not open, which is exactly when
/// someone is asking.
async fn s3_ingest_state(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "auto-ingest state requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(o) => o,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let sources = match er_entities::s3_ingest_cursor::read::by_org(&client, &d.id).await {
        Ok(rows) => rows,
        Err(e) => return pg_err(e),
    };
    Json(json!({
        "bucket": org_row.s3_ingest_bucket,
        "prefix": org_row.s3_ingest_prefix,
        "sources": sources.iter().map(|c| json!({
            "source": c.source,
            "object_key": c.object_key,
            "size_bytes": c.size_bytes,
            "delivery_id": c.delivery_id,
            // The entity's own names. A wire rename to
            // `first_ingested_at`/`last_ingested_at` read better in isolation
            // and was dropped: it is a second vocabulary for one column, the
            // generated `S3IngestCursor` binding already describes what each
            // means, and `mock-fabrication.test.ts` is right that a field no
            // entity declares has to be accounted for rather than assumed.
            "created_at": pg::ts(&c.created_at),
            "updated_at": pg::ts(&c.updated_at),
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

/// Viewer+: the 20 most recent runs (`GET /v1/orgs/{org}/datasets/{ds}/runs`), a bare array.
async fn runs_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, dataset| {
        let auto_merge = auto_merge_from_env(&dataset.env);
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        match read::runs_list(session, snapshot, auto_merge) {
            Ok(items) => Json::<Vec<read::RunItem>>(items).into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// `GET …/runs/{run_id}/entity-events`: one keyset page of a run's events.
#[derive(Serialize, utoipa::ToSchema)]
struct RunEventPage {
    items: Vec<read::RunEventItem>,
    run_id: String,
    snapshot: i64,
    next_cursor: Option<String>,
}

/// The query parameters of `run_entity_events`.
#[derive(Debug, Clone, Default, Deserialize)]
struct RunEntityEventsQuery {
    /// The opaque `next_cursor` of the previous page; omit for the first page.
    cursor: Option<String>,
    /// Only events of this type.
    event_type: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
}

/// Viewer+: one run's entity events
/// (`GET /v1/orgs/{org}/datasets/{ds}/runs/{run_id}/entity-events`). Keyset page; query
/// `event_type`, `cursor`, `limit`.
///
/// The detail behind the `entity.*` webhook aggregate. Those events carry a
/// count per kind rather than a row per entity — a run over a large corpus
/// writes millions of ledger rows, and O3a left entity events out of the
/// catalog precisely because a POST each would be worse than none. That trade
/// is only lossless if the rows stay retrievable, which is this endpoint: the
/// aggregate's `detail_path` points here, already narrowed to its kind.
async fn run_entity_events(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, run_id)): Path<(String, String, String)>,
    Query(params): Query<RunEntityEventsQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let (snapshot, after) = match read::page_start(session, params.cursor.as_deref()) {
            Ok(x) => x,
            Err(read::PageStartError::BadCursor) => {
                return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "invalid cursor");
            }
            Err(read::PageStartError::Lake(e)) => {
                return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}"));
            }
        };
        let limit = read::parse_limit(params.limit.as_deref());
        match read::entity_events_by_run(
            session,
            snapshot,
            &run_id,
            params.event_type.as_deref().filter(|v| !v.is_empty()),
            after.as_deref(),
            limit,
        ) {
            Ok((items, next_cursor)) => Json(RunEventPage {
                items,
                run_id,
                snapshot,
                next_cursor,
            })
            .into_response(),
            Err(e) => detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}")),
        }
    })
    .await
    .unwrap_or_else(|response| *response)
}

/// Load an org's `source_system -> priority_rank` map from its active published
/// config (needed only by the `source_priority` master-election policy).
async fn org_source_ranks(
    state: &AppState,
    org: &str,
) -> Result<std::collections::BTreeMap<String, i64>, Box<axum::response::Response>> {
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "read API requires Postgres",
        )));
    };
    let client = connect_pg(dsn).await?;
    // Via the org row, so the version lookup gets the org id. Passing the NAME
    // here made this return "no published config" for every org that had one,
    // which broke the whole `source_priority` policy.
    let org_row = org_or_404(&client, org).await?;
    let config = org_active_config(&client, &org_row).await?;
    Ok(config
        .sources
        .iter()
        .map(|(name, spec)| (name.clone(), spec.priority_rank))
        .collect())
}

/// `GET …/merge-plans` (JSON form).
#[derive(Serialize, utoipa::ToSchema)]
struct MergePlanList {
    items: Vec<read::MergePlan>,
    /// The dataset's result type, `person` or `account`.
    entity_type: &'static str,
}

/// The query parameters of `merge_plans`.
#[derive(Debug, Clone, Default, Deserialize)]
struct MergePlansQuery {
    /// `csv` for a text/csv export; JSON otherwise.
    format: Option<String>,
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// The master-election policy (default `most_attributes`).
    policy: Option<String>,
    /// Inclusive lower bound on the timestamp (any form `timestamptz` accepts).
    since: Option<String>,
}

/// Viewer+: merge plans for entities touched by a merge/member-add
/// (`GET /v1/orgs/{org}/datasets/{ds}/merge-plans`). Query: `policy` (master-election, default
/// `most_attributes`), `since` (ISO8601), `limit`, `format` (json|csv).
async fn merge_plans(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<MergePlansQuery>,
) -> impl IntoResponse {
    let policy = params
        .policy
        .as_deref()
        .unwrap_or(er_golden::DEFAULT_MASTER_ELECTION_POLICY);
    let (entity_type, items) =
        match load_merge_plans(&principal, &state, &org, &ds, policy, &params).await {
            Ok(report) => report,
            Err(response) => return *response,
        };
    if params.format.as_deref() == Some("csv") {
        let csv = read::merge_plans_csv(&items, entity_type);
        (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8")],
            csv,
        )
            .into_response()
    } else {
        Json(MergePlanList {
            items,
            entity_type: match entity_type {
                er_config::EntityType::Person => "person",
                er_config::EntityType::Account => "account",
            },
        })
        .into_response()
    }
}

async fn load_merge_plans(
    principal: &Principal,
    state: &AppState,
    org: &str,
    ds: &str,
    policy: &str,
    params: &MergePlansQuery,
) -> Result<(er_config::EntityType, Vec<read::MergePlan>), Box<axum::response::Response>> {
    guard(principal, org, Role::Viewer).map_err(|error| Box::new(error.into_response()))?;
    if !er_golden::MASTER_ELECTION_POLICIES.contains(&policy) {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown master-election policy '{policy}'"),
        )));
    }
    // source_priority is the only policy that needs the config's source ranks.
    let source_ranks = if policy == "source_priority" {
        Some(org_source_ranks(state, org).await?)
    } else {
        None
    };
    let policy = policy.to_owned();
    let dataset = dataset_for_lake(state, org, ds).await?;
    let entity_type = if dataset.entity_type == "account" {
        er_config::EntityType::Account
    } else {
        er_config::EntityType::Person
    };
    let limit = read::parse_limit(params.limit.as_deref());
    let since = params.since.clone();
    with_dataset_lake(dataset, move |session, _dataset| {
        read::merge_plans(
            session,
            &policy,
            since.as_deref(),
            source_ranks.as_ref(),
            limit,
            entity_type,
        )
        .map(|items| (entity_type, items))
        .map_err(|error| {
            Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake read: {error}"),
            ))
        })
    })
    .await?
}

/// Job kinds that may be scheduled (`erserver.policy.SCHEDULABLE_KINDS`).
///
/// Public so `tests/dispatch_coverage.rs` can check every one of them is
/// actually routed. `train` sat in this list with no dispatcher arm, failing
/// every time it fired; a list of kinds the scheduler will enqueue is a promise
/// that something handles them.
pub const SCHEDULABLE_KINDS: [&str; 8] = [
    "run_all_full",
    "run_all_incremental",
    "correct",
    "train",
    "lake_maintain",
    // O5c. Harmless to schedule on a tenant with no `approval.tag`: the arm
    // reads the config, finds no gate, and does nothing.
    "apply_approved",
    // A profile is worth scheduling because its value is comparative: one
    // profile describes a corpus, a series of them shows it drifting. Params
    // default to the standardized corpus at tier 1 with exact distinct counts,
    // so a bare `{}` schedule is the useful one.
    "profile",
    // The Salesforce poll (spec 1.24: incremental by default). A schedule is
    // the whole point of an incremental extract — its params carry the
    // connection, object and source, validated at schedule-create time by the
    // same parser the executor uses.
    "extract",
];

/// Whether a cron expression is one the scheduler can actually run.
///
/// This defers to [`cron::Cron::parse`], the same parser the dispatcher's tick
/// uses, so the API cannot accept a schedule that would never fire. The previous
/// check was charset-only and happily stored `60 * * * *` and `*/0 * * * *`.
fn valid_cron(s: &str) -> bool {
    cron::Cron::parse(s).is_ok()
}

#[derive(Deserialize)]
struct ScheduleIn {
    kind: String,
    cron: String,
    #[serde(default)]
    params: Option<Value>,
}

#[derive(Deserialize)]
struct ScheduleUpdateIn {
    enabled: bool,
}

/// Admin+: create an API-sourced schedule (`POST /v1/orgs/{org}/datasets/{ds}/schedules`).
async fn create_schedule(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<ScheduleIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    if body.kind == result_delivery::KIND {
        // One way to schedule a delivery, so there is one place it can be
        // turned off: the destination owns its schedule (#1607).
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a delivery is scheduled by its destination: set the binding's trigger to a cron \
             (PATCH …/bindings/{binding_id})",
        );
    }
    if !SCHEDULABLE_KINDS.contains(&body.kind.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("kind '{}' is not schedulable", body.kind),
        );
    }
    if !valid_cron(&body.cron) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("invalid cron expression: '{}'", body.cron),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "schedules require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let params = body.params.unwrap_or_else(|| json!({}));
    // An extract schedule's params are its whole meaning — a bare `{}` would
    // enqueue jobs that fail at planning, forever, on a cron. Validated by the
    // same parser the executor uses, the `dataset_profile_run` rule.
    if body.kind == "extract"
        && let Err(message) = crate::extract_params::ExtractRequest::from_params(&params)
    {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message);
    }
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::create_schedule(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        &body.kind,
        &body.cron,
        &params,
    )
    .await
    {
        Ok(schedule_id) => (
            StatusCode::CREATED,
            Json(ScheduleCreated {
                id: schedule_id,
                kind: body.kind,
                cron: body.cron,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Viewer+: list an org's schedules (`GET /v1/orgs/{org}/datasets/{ds}/schedules`).
async fn schedules_index(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "schedules require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::list_schedules(&client, &d.id).await {
        Ok(rows) => {
            Json::<Vec<ScheduleItem>>(rows.iter().map(ScheduleItem::from).collect()).into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Admin+: enable/disable a schedule
/// (`PATCH /v1/orgs/{org}/datasets/{ds}/schedules/{schedule_id}`).
/// Config/system-owned rows refuse (409).
async fn update_schedule(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, schedule_id)): Path<(String, String, String)>,
    Json(body): Json<ScheduleUpdateIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "schedules require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::set_schedule_enabled(&client, &d.id, &schedule_id, body.enabled).await {
        Ok(true) => Json(ScheduleToggled {
            id: schedule_id,
            enabled: body.enabled,
        })
        .into_response(),
        Ok(false) => detail_err(
            StatusCode::CONFLICT,
            "schedule is unknown, belongs to another org, or is config-owned",
        ),
        Err(e) => pg_err(e),
    }
}

/// Admin+: delete a schedule (`DELETE /v1/orgs/{org}/datasets/{ds}/schedules/{schedule_id}`).
async fn delete_schedule(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, schedule_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "schedules require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    // A binding's schedule goes with its binding (#1605): deleting it here
    // would leave the binding pointing at nothing — and the foreign key
    // refuses it anyway, as an opaque 500.
    match pg::list_schedules(&client, &d.id).await {
        Ok(rows)
            if rows
                .iter()
                .any(|s| s.id == schedule_id && s.source == "binding") =>
        {
            return detail_err(
                StatusCode::CONFLICT,
                format!(
                    "schedule {schedule_id} belongs to a dataset binding; change the binding's \
                     cadence or remove the binding instead"
                ),
            );
        }
        Ok(_) => {}
        Err(e) => return pg_err(e),
    }
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::delete_schedule(&client, &d.id, &schedule_id).await {
        Ok(deleted) => Json(Deleted { deleted }).into_response(),
        Err(e) => pg_err(e),
    }
}

/// `POST /v1/orgs/{org}/api-keys`: the new key. `key` is the plaintext, shown
/// exactly once; only its hash is stored.
#[derive(Serialize, utoipa::ToSchema)]
struct KeyIssued {
    id: String,
    key: String,
    role: &'static str,
}

/// `DELETE /v1/orgs/{org}/api-keys/{key_id}`: whether a live key was revoked.
#[derive(Serialize, utoipa::ToSchema)]
struct KeyRevoked {
    revoked: bool,
}

/// A delete's outcome: false when there was nothing (of this org's) to delete.
#[derive(Serialize, utoipa::ToSchema)]
struct Deleted {
    deleted: bool,
}

/// One dataset schedule.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct ScheduleItem {
    id: String,
    /// The job kind it enqueues.
    kind: String,
    cron: String,
    enabled: bool,
    /// `api` or `config`: a config-owned schedule is changed by publishing.
    source: String,
    last_enqueued_at: Option<String>,
    /// What each job this schedule enqueues runs with: for a Salesforce pull
    /// (`extract`) the connection, object, source and mode; for a `profile`
    /// its subject. Limited to the keys the kind's job reads, so a key nothing
    /// reads is never echoed back. Never a credential: a pull names its
    /// connection by `connection_id`, and the connection's secret stays on the
    /// connection.
    #[schema(value_type = Object)]
    params: Value,
}

impl From<&pg::ScheduleRow> for ScheduleItem {
    fn from(s: &pg::ScheduleRow) -> Self {
        Self {
            id: s.id.clone(),
            kind: s.kind.clone(),
            cron: s.cron.clone(),
            enabled: s.enabled,
            source: s.source.clone(),
            last_enqueued_at: s.last_enqueued_at.clone(),
            params: schedule_params_view(&s.kind, &s.params),
        }
    }
}

/// The params keys each schedulable kind's job reads, and so the only keys
/// the schedules list serves (#1648).
///
/// An allowlist rather than the stored document, because the stored document
/// is free JSON for every kind but `extract` (validated by its executor's
/// parser at create time) and the list is Viewer+: anything an admin stored
/// under a key no job reads would otherwise reach every viewer of the dataset.
/// No key here carries a credential. A pull names its connection by id; the
/// connection's secret lives on the connection row and is never in params.
/// A key an executor starts reading and this table does not name is simply not
/// shown, which is the safe direction for the two to drift apart in.
///
/// - `extract`: what `ExtractRequest::from_params` reads.
/// - `profile`: what `ProfileRequest::from_params` reads.
/// - the run kinds: the two keys `RunContext::resolve` reads that a schedule
///   can mean (the delivery pin is an upload's, never a schedule's).
/// - `lake_maintain`, `apply_approved`: none.
const SCHEDULE_PARAM_KEYS: [(&str, &[&str]); 8] = [
    (
        "extract",
        &[
            "connection_id",
            "object",
            "source",
            "mode",
            "where",
            "exclude_converted_leads",
        ],
    ),
    (
        "profile",
        &[
            "subject",
            "source",
            "tier",
            "sample",
            "sample_seed",
            "exact_distinct",
        ],
    ),
    ("run_all_full", &["skip_ingest", "segment"]),
    ("run_all_incremental", &["skip_ingest", "segment"]),
    ("correct", &["skip_ingest", "segment"]),
    ("train", &["skip_ingest", "segment"]),
    ("lake_maintain", &[]),
    ("apply_approved", &[]),
];

/// A schedule's stored params, projected to the keys [`SCHEDULE_PARAM_KEYS`]
/// names for its kind. Always an object: a kind it does not name (a row older
/// than a kind's retirement) and a non-object document both answer `{}`.
fn schedule_params_view(kind: &str, params: &Value) -> Value {
    let keys = SCHEDULE_PARAM_KEYS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or(&[][..], |(_, keys)| *keys);
    let mut view = serde_json::Map::new();
    if let Some(stored) = params.as_object() {
        for key in keys {
            if let Some(value) = stored.get(*key) {
                view.insert((*key).to_string(), value.clone());
            }
        }
    }
    Value::Object(view)
}

/// `POST …/schedules`: the schedule just created.
#[derive(Serialize, utoipa::ToSchema)]
struct ScheduleCreated {
    id: String,
    kind: String,
    cron: String,
}

/// `PATCH …/schedules/{schedule_id}`: the schedule's new enabled state.
#[derive(Serialize, utoipa::ToSchema)]
struct ScheduleToggled {
    id: String,
    enabled: bool,
}

/// One active webhook, without its secret.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct WebhookItem {
    id: String,
    url: String,
    /// Subscribed event names; empty subscribes to all.
    events: Value,
    active: bool,
    /// The dataset whose events this webhook receives, by name; `null`
    /// receives every dataset's events and the org-level ones.
    dataset: Option<String>,
}

impl WebhookItem {
    /// The listed form of `w`, naming its dataset scope from `dataset_names`
    /// (dataset id → name). The row stores the id; the API speaks names,
    /// because a name is the handle every dataset path takes.
    fn from_wire(
        w: &er_entities::webhook::WebhookWire,
        dataset_names: &std::collections::HashMap<String, String>,
    ) -> Self {
        Self {
            id: w.id.clone(),
            url: w.url.clone(),
            events: w.events.clone(),
            active: w.active,
            dataset: w
                .dataset_id
                .as_ref()
                .map(|id| dataset_names.get(id).cloned().unwrap_or_else(|| id.clone())),
        }
    }
}

/// `POST /v1/orgs/{org}/webhooks`: the webhook, with its signing secret shown
/// once.
#[derive(Serialize, utoipa::ToSchema)]
struct WebhookCreated {
    id: String,
    url: String,
    events: Vec<String>,
    /// The HMAC-SHA256 key for `X-ER-Signature`; not returned again.
    secret: String,
    /// Always true.
    active: bool,
    /// The dataset this webhook is scoped to, by name; `null` is org-wide.
    dataset: Option<String>,
}

/// `GET /v1/orgs/{org}/webhooks/deliveries`: recent delivery attempts.
#[derive(Serialize, utoipa::ToSchema)]
struct WebhookDeliveryList {
    deliveries: Vec<er_entities::webhook_delivery::WebhookDeliveryWire>,
}

/// One subscribable event.
#[derive(Serialize, utoipa::ToSchema)]
struct WebhookEventItem {
    event: &'static str,
    description: &'static str,
}

/// `GET /v1/orgs/{org}/webhooks/events`: every event a webhook can subscribe to.
#[derive(Serialize, utoipa::ToSchema)]
struct WebhookEventCatalog {
    events: Vec<WebhookEventItem>,
}

/// `POST /v1/orgs/{org}/webhooks`.
///
/// `deny_unknown_fields` matters more here than as hygiene: the stored column
/// is `dataset_id`, so a client that sends that name instead of `dataset` would
/// otherwise get an org-wide subscription — every dataset's events — while
/// believing it had scoped one. Refused, it learns the field's name instead.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WebhookIn {
    url: String,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    secret: Option<String>,
    /// Scope the webhook to one dataset, by name: it then receives only that
    /// dataset's events. Omitted, it receives every dataset's events and the
    /// org-level ones.
    #[serde(default)]
    dataset: Option<String>,
}

/// A fresh HMAC signing secret: 24 random bytes, hex-encoded (same shape as an
/// API-key secret).
fn gen_webhook_secret() -> String {
    use rand::Rng;
    let mut buf = [0u8; 24];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

/// Viewer+: the event types this system can emit
/// (`GET /v1/orgs/{org}/webhooks/events`).
///
/// Discovery, so a tenant wiring up a subscription can see what exists instead
/// of guessing. It is the same list registration validates against, so the two
/// cannot disagree.
async fn webhook_events_catalog(
    principal: Principal,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    Json(WebhookEventCatalog {
        events: webhook::EVENT_CATALOG
            .iter()
            .map(|(event, description)| WebhookEventItem { event, description })
            .collect(),
    })
    .into_response()
}

/// Viewer+: the segments the active config declares
/// (`GET /v1/orgs/{org}/datasets/{ds}/segments`).
///
/// The same discovery reason as the webhook catalog: a run names a segment, so
/// the names have to be obtainable. Returning the predicate alongside each name
/// is deliberate — it is the tenant's own published config, and an operator
/// choosing how to split a long run needs to see what each slice covers.
async fn segments_catalog(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return Json(json!({ "segments": [] })).into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let config = match dataset_active_config(&client, &d).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let segments: Vec<serde_json::Value> = config
        .segments
        .iter()
        .map(|(name, predicate)| json!({ "name": name, "predicate": predicate }))
        .collect();
    Json(json!({ "segments": segments })).into_response()
}

/// Viewer+: the delivery log (`GET /v1/orgs/{org}/webhooks/deliveries`),
/// newest first, optionally narrowed by `webhook_id` or `state`.
///
/// This answers the question the old inline-and-discard path could not: did my
/// endpoint actually receive the event, and if not, why. Every emit site used
/// to POST inline and drop the result with `let _ =`, so a subscriber that was
/// unreachable for a moment missed the event permanently and silently.
///
/// The payload is included: it is the tenant's own event body, and seeing what
/// was actually sent is most of the value of a delivery log. The subscriber's
/// SECRET is not — it lives on the webhook row and is returned once, at
/// registration, like an API key.
async fn webhook_deliveries(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<DeliveryQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "webhooks require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    if let Some(bad) = q
        .state
        .as_deref()
        .filter(|s| !["pending", "delivered", "failed"].contains(s))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown state '{bad}' (pending, delivered, failed)"),
        );
    }
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    match er_entities::webhook_delivery::read::page(
        &client,
        &org_row.id,
        q.webhook_id.as_deref(),
        q.state.as_deref(),
        limit,
    )
    .await
    {
        Ok(rows) => Json(WebhookDeliveryList {
            deliveries: rows
                .iter()
                .map(er_entities::webhook_delivery::WebhookDeliveryWire::from)
                .collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
struct DeliveryQuery {
    webhook_id: Option<String>,
    state: Option<String>,
    limit: Option<i64>,
}

/// Admin+: register an outbound webhook (`POST /v1/orgs/{org}/webhooks`). The
/// HMAC signing `secret` is caller-supplied or generated, and returned ONCE
/// (never listed thereafter, like an API key).
///
/// Delivery — signing each event payload with the secret and POSTing it to
/// `url` — is the infra-bound part (a background sender, not run in this
/// sandbox); this endpoint manages the registration.
async fn create_webhook(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<WebhookIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    if body.url.trim().is_empty() {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "url is required");
    }
    // The outbound-URL guard. Without it an admin in any tenant could aim the
    // control plane at cloud instance metadata or a cluster-internal service
    // and the dispatcher would POST job payloads to it — the egress policy is
    // deliberately unrestricted, so nothing else was stopping this. Refused
    // here so a bad URL never reaches the table; the delivery path re-checks,
    // because DNS can change between the two.
    if let Err(rejection) = urlguard::check(&body.url, urlguard::Egress::Guarded).await {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, rejection.to_string()).into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "webhooks require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // The dataset scope (#1609), resolved within THIS org only, so another
    // org's dataset of the same name is simply not found. A 422 rather than
    // `dataset_or_404`'s 404: the path resource (the org) exists, and it is the
    // body that names something absent. A purging dataset is absent too — it
    // 404s on every route, so a subscription to it would never hear anything.
    let dataset = match body.dataset.as_deref().map(str::trim) {
        None => None,
        Some("") => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "dataset, when given, names a dataset; omit it for an org-wide webhook",
            );
        }
        Some(name) => match pg::get_dataset(&client, &org_row.id, name).await {
            Ok(Some(d)) if d.state != "purging" => Some(d),
            Ok(_) => {
                return detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("no dataset '{name}' in org '{org}'"),
                );
            }
            Err(e) => return pg_err(e),
        },
    };
    let secret = body
        .secret
        .filter(|s| !s.is_empty())
        .unwrap_or_else(gen_webhook_secret);
    // Validate against the catalog. Previously `events` was a free-form array
    // and `webhooks_for_delivery` merely tested containment, so a subscription
    // to a non-existent type (or a typo like `job.succeeded`) was accepted and
    // then never delivered to — a silence nobody could diagnose.
    let unknown: Vec<&str> = body
        .events
        .iter()
        .map(String::as_str)
        .filter(|e| !webhook::is_known_event(e))
        .collect();
    if !unknown.is_empty() {
        let known: Vec<&str> = webhook::EVENT_CATALOG.iter().map(|(n, _)| *n).collect();
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "unknown event type(s) {}; this system emits {} (see \
                 GET /v1/orgs/{{org}}/webhooks/events)",
                unknown.join(", "),
                known.join(", ")
            ),
        );
    }
    let events = json!(body.events);
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::create_webhook(
        &client,
        &org_row.id,
        dataset.as_ref().map(|d| d.id.as_str()),
        &body.url,
        &events,
        &secret,
    )
    .await
    {
        Ok(webhook_id) => {
            let dataset_name = dataset.map(|d| d.name);
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                dataset_name.as_deref(),
                "webhook.create",
                &json!({ "webhook_id": webhook_id, "url": body.url }),
            )
            .await;
            (
                StatusCode::CREATED,
                Json(WebhookCreated {
                    id: webhook_id,
                    url: body.url,
                    events: body.events,
                    secret,
                    active: true,
                    dataset: dataset_name,
                }),
            )
                .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Viewer+: list an org's active webhooks (`GET /v1/orgs/{org}/webhooks`); the
/// signing secret is never listed.
async fn webhooks_index(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "webhooks require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Every dataset of the org, purging ones included, so a webhook scoped to
    // a dataset being purged still names it rather than showing a bare id.
    let dataset_names = match pg::list_datasets(&client, &org_row.id).await {
        Ok(ds) => ds
            .into_iter()
            .map(|d| (d.id, d.name))
            .collect::<std::collections::HashMap<_, _>>(),
        Err(e) => return pg_err(e),
    };
    match pg::list_webhooks(&client, &org_row.id).await {
        Ok(rows) => Json::<Vec<WebhookItem>>(
            rows.iter()
                .map(|w| WebhookItem::from_wire(w, &dataset_names))
                .collect(),
        )
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// `GET /v1/orgs/{org}/tags`: the org's tags (or those on one subject).
#[derive(Serialize, utoipa::ToSchema)]
struct TagList {
    tags: Vec<er_entities::tag::TagWire>,
}

/// `GET …/tags/{tag_id}/subjects`: what one tag is applied to.
#[derive(Serialize, utoipa::ToSchema)]
struct TagSubjects {
    subjects: Vec<er_entities::tagging::TaggingWire>,
}

/// `GET …/taggings`: every tagging in a dataset, capped.
#[derive(Serialize, utoipa::ToSchema)]
struct TaggingList {
    taggings: Vec<er_entities::tagging::TaggingWire>,
    /// True when the cap cut the list: the caller has not seen every tagging.
    truncated: bool,
}

// The public bulk tag read and the browser export use the same cap. Larger
// tenants need a different join strategy so the file cannot imply completeness.
const TAGGINGS_CAP: usize = 100_000;

/// `POST …/tags/{tag_id}/apply`: always `true` (a missing tag is a 404).
#[derive(Serialize, utoipa::ToSchema)]
struct TagApplied {
    applied: bool,
}

/// `POST …/tags/{tag_id}/unapply`: always `true` (an absent tagging is a 404).
#[derive(Serialize, utoipa::ToSchema)]
struct TagRemoved {
    removed: bool,
}

/// `DELETE /v1/orgs/{org}/tags/{tag_id}`: always `true` (unknown is a 404).
#[derive(Serialize, utoipa::ToSchema)]
struct TagRetired {
    retired: bool,
}

/// `GET …/staged`: how many steward actions await the next reconcile.
#[derive(Serialize, utoipa::ToSchema)]
struct StagedCount {
    pending_count: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagIn {
    name: String,
    #[serde(default)]
    description: Option<String>,
    /// The minimum role allowed to apply the tag — `steward` (the route
    /// default) or `admin`. Omitted means steward.
    #[serde(default)]
    apply_min_role: Option<String>,
}

/// The query parameters of `tags_index`.
#[derive(Debug, Clone, Default, Deserialize)]
struct TagsIndexQuery {
    /// With `subject_type`: only tags applied to this subject.
    subject_id: Option<String>,
    /// The subject kind (`entity`, `record`, …).
    subject_type: Option<String>,
}

/// Viewer+: the tenant's tag vocabulary, or the tags on one subject
/// (`GET /v1/orgs/{org}/tags`, optionally `?subject_type=&subject_id=`).
///
/// One route for both because a caller rendering chips and a caller rendering a
/// filter want the same shape; the subject pair narrows it. Viewer+, since
/// seeing how work is labelled is not changing it.
async fn tags_index(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Query(params): Query<TagsIndexQuery>,
) -> impl IntoResponse {
    match tag_list(&principal, &state, &org, params).await {
        Ok(tags) => Json(TagList { tags }).into_response(),
        Err(response) => *response,
    }
}

async fn tag_list(
    principal: &Principal,
    state: &AppState,
    org: &str,
    params: TagsIndexQuery,
) -> Result<Vec<er_entities::tag::TagWire>, Box<axum::response::Response>> {
    guard(principal, org, Role::Viewer).map_err(|error| Box::new(error.into_response()))?;
    let Some(dsn) = &state.dsn else {
        return Err(Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "tags require Postgres",
        )));
    };
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    let subject = (params.subject_type.as_deref(), params.subject_id.as_deref());
    let found = match subject {
        (Some(kind), Some(id)) => {
            if !pg::is_tag_subject(kind) {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("subject_type must be one of {:?}", pg::TAG_SUBJECT_KINDS),
                )));
            }
            pg::tags_for_subject(&client, &org_row.id, kind, id).await
        }
        // Half a subject is a caller bug, not a request for the whole
        // vocabulary: answering the unfiltered list would look like "this thing
        // has every tag".
        (Some(_), None) | (None, Some(_)) => {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "subject_type and subject_id must be given together",
            )));
        }
        (None, None) => pg::list_tags(&client, &org_row.id).await,
    };
    let tags = found.map_err(|error| Box::new(pg_err(error)))?;
    Ok(tags.iter().map(er_entities::tag::TagWire::from).collect())
}

/// Steward+: add a label to the vocabulary (`POST /v1/orgs/{org}/tags`).
///
/// Steward rather than admin: naming the work is part of doing it, and a
/// steward who cannot create a tag will put the distinction in a note field
/// where nothing can filter on it.
async fn create_tag(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<TagIn>,
) -> impl IntoResponse {
    create_tag_action(principal, state, org, body, None, None).await
}

async fn create_tag_action(
    principal: Principal,
    state: AppState,
    org: String,
    body: TagIn,
    for_subject: Option<(&str, TagApplyIn)>,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let name = body.name.trim();
    if name.is_empty() {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "name is required");
    }
    if name.len() > 100 {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "name is at most 100 characters",
        );
    }
    // Case-insensitive because the unique index is case-sensitive: a
    // case-sensitive check would let `Merge` squat on the system's `merge`.
    if pg::RESERVED_TAG_NAMES
        .iter()
        .any(|r| r.eq_ignore_ascii_case(name))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "{name:?} is reserved for a tag the platform writes itself; reserved names are {:?}",
                pg::RESERVED_TAG_NAMES
            ),
        );
    }
    let apply_min_role = match body.apply_min_role.as_deref() {
        None => None,
        Some(s @ ("steward" | "admin")) => Some(s.to_string()),
        // `viewer` is below the route's floor and `operator` would lock the
        // admins out of their own vocabulary — neither is a real choice.
        Some(other) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("apply_min_role must be steward or admin, got {other:?}"),
            );
        }
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "tags require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let subject = if let Some((dataset, subject)) = for_subject {
        if !pg::is_tag_subject(&subject.subject_type) || subject.subject_id.trim().is_empty() {
            return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "invalid tag subject");
        }
        let dataset = match dataset_or_404(&client, &org_row, dataset).await {
            Ok(row) => row,
            Err(response) => return *response,
        };
        Some((dataset.id, subject))
    } else {
        None
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let description = body
        .description
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty());
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(error) => return pg_err(error),
    };
    match pg::create_tag(
        &tx,
        &org_row.id,
        name,
        description,
        apply_min_role.as_deref(),
        &principal.actor,
    )
    .await
    {
        Ok(Some(tag)) => {
            if let Some((dataset_id, subject)) = subject {
                match pg::apply_tag(
                    &tx,
                    &org_row.id,
                    Some(&dataset_id),
                    &tag.id,
                    &subject.subject_type,
                    &subject.subject_id,
                    &principal.actor,
                )
                .await
                {
                    Ok(true) => {}
                    Ok(false) => return detail_err(StatusCode::CONFLICT, "tag no longer exists"),
                    Err(error) => return pg_err(error),
                }
            }
            if let Err(error) = finish_tag_action(tx, audit).await {
                return pg_err(error);
            }
            (
                StatusCode::CREATED,
                Json(er_entities::tag::TagWire::from(&tag)),
            )
                .into_response()
        }
        // The partial unique index is what rejects a duplicate, so a race
        // between two stewards naming the same tag ends here rather than
        // creating two tags one filter cannot tell apart.
        Ok(None) => detail_err(
            StatusCode::CONFLICT,
            format!("a tag named {name:?} already exists"),
        ),
        Err(e) => pg_err(e),
    }
}

/// Admin+: retire a tag (`DELETE /v1/orgs/{org}/tags/{tag_id}`).
///
/// Admin rather than steward, because retiring affects every subject the tag
/// was applied to and every filter that names it — a wider blast radius than
/// applying one. A SOFT delete: see the entity's `active` column for why a hard
/// one would fail for exactly the tags that had been used.
async fn retire_tag(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, tag_id)): Path<(String, String)>,
) -> impl IntoResponse {
    retire_tag_action(principal, state, org, tag_id, None).await
}

async fn retire_tag_action(
    principal: Principal,
    state: AppState,
    org: String,
    tag_id: String,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "tags require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::tag_by_id(&client, &org_row.id, &tag_id).await {
        // A system tag names a mark the platform writes; retiring it by hand
        // would leave the action that set it writing a tag that reads as
        // gone. 422 rather than 403: no role may do this, so it is not a
        // role denial.
        Ok(Some(tag)) if tag.kind == "system" => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "{:?} is a system tag; the platform retires its own",
                    tag.name
                ),
            );
        }
        Ok(Some(_)) => {}
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, "no such tag"),
        Err(e) => return pg_err(e),
    }
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(error) => return pg_err(error),
    };
    match pg::retire_tag(&tx, &org_row.id, &tag_id).await {
        // A JSON body rather than 204, matching `delete_webhook`: the BFF's only
        // forwarding helper parses the response as JSON, so a 204 reaches it as
        // `SyntaxError: Unexpected end of JSON input` — the upstream write
        // succeeds and the UI shows an error. No control-plane mutation here
        // answers 204, and this is why.
        Ok(true) => {
            if let Err(error) = finish_tag_action(tx, audit).await {
                return pg_err(error);
            }
            Json(TagRetired { retired: true }).into_response()
        }
        Ok(false) => detail_err(StatusCode::NOT_FOUND, "no such tag"),
        Err(e) => pg_err(e),
    }
}

async fn finish_tag_action(
    tx: tokio_postgres::Transaction<'_>,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> Result<(), tokio_postgres::Error> {
    if let Some(audit) = audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if audit.is_some() {
        web_mutation_audit::ImpersonatedMutation::log_success();
    }
    Ok(())
}

/// The link kinds the API accepts, mirroring `entity_link.kind`'s accepted
/// values. Checked here rather than left to the column constraint so a typo
/// comes back as a 422 naming the alternatives instead of a 500 naming a
/// Postgres check.
pub const LINK_KINDS: [&str; 3] = ["household", "company", "related"];

#[derive(Deserialize)]
struct EntityLinkIn {
    parent_entity_id: String,
    child_entity_id: String,
    kind: String,
    #[serde(default)]
    note: Option<String>,
}

/// `GET …/entities/{entity_id}/links`: the entity's links, either direction.
#[derive(Serialize, utoipa::ToSchema)]
struct EntityLinkList {
    items: Vec<er_entities::entity_link::EntityLinkWire>,
}

/// `DELETE …/entity-links/{link_id}`: the id of the link removed.
#[derive(Serialize, utoipa::ToSchema)]
struct EntityLinkDeleted {
    deleted: String,
}

/// Steward+: link two entities WITHOUT merging them
/// (`POST /v1/orgs/{org}/datasets/{ds}/entity-links`), or correct an existing link of the
/// same kind.
///
/// The product has one answer to "these two records belong together" — merge
/// them — and that answer is wrong for a husband and wife at one address, or a
/// subsidiary and its parent. Merging loses the distinction and no later run
/// recovers it; recording nothing loses the relationship.
///
/// Steward, not admin: this is the same judgement a steward already makes when
/// they resolve a review, and it is strictly LESS destructive than the merge
/// they can already perform. Gating it higher would mean the cheapest way to
/// record "these are related" is to merge them, which is the outcome this
/// exists to avoid.
async fn create_entity_link(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<EntityLinkIn>,
) -> impl IntoResponse {
    create_entity_link_with_audit(principal, state, (org, ds), body, None).await
}

async fn create_entity_link_with_audit(
    principal: Principal,
    state: AppState,
    (org, ds): (String, String),
    body: EntityLinkIn,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if !LINK_KINDS.contains(&body.kind.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("kind must be one of {LINK_KINDS:?}"),
        );
    }
    let (parent, child) = (body.parent_entity_id.trim(), body.child_entity_id.trim());
    if parent.is_empty() || child.is_empty() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "parent_entity_id and child_entity_id are required",
        );
    }
    // A self-link is meaningless and would render as an entity in its own
    // household — refused here because nothing downstream would notice.
    if parent == child {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "an entity cannot be linked to itself",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "entity links require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let scope = (&*org_row.id, &*d.id);
    let pair = (parent, child);
    let result = match staff_audit {
        Some(audit) => {
            async {
                let tx = client.transaction().await?;
                let rows = store_entity_link(&tx, scope, pair, &body, &principal.actor).await?;
                audit.record(&tx).await?;
                tx.commit().await?;
                Ok::<_, tokio_postgres::Error>(rows)
            }
            .await
        }
        None => store_entity_link(&client, scope, pair, &body, &principal.actor).await,
    };
    match result {
        Ok(rows) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "entity.link",
                &json!({ "parent": parent, "child": child, "kind": body.kind }),
            )
            .await;
            // `upsert` is `INSERT … RETURNING`, so it always yields its row.
            let Some(link) = rows.first() else {
                return detail_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the link upsert returned no row",
                );
            };
            (
                StatusCode::CREATED,
                Json(er_entities::entity_link::EntityLinkWire::from(link)),
            )
                .into_response()
        }
        Err(e) => pg_err(e),
    }
}

async fn store_entity_link(
    client: &impl tokio_postgres::GenericClient,
    (org, ds): (&str, &str),
    (parent, child): (&str, &str),
    body: &EntityLinkIn,
    actor: &str,
) -> Result<Vec<er_entities::entity_link::EntityLink>, tokio_postgres::Error> {
    // The command always records a steward's own judgement as manual.
    er_entities::entity_link::create::upsert(
        client,
        &er_ids::new_v7(),
        org,
        Some(ds),
        parent,
        child,
        &body.kind,
        "manual",
        body.note.as_deref(),
        actor,
    )
    .await
}

/// Viewer+: every link touching one entity, from either side
/// (`GET /v1/orgs/{org}/datasets/{ds}/entities/{entity_id}/links`).
async fn entity_links(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "entity links require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match er_entities::entity_link::read::for_entity(&client, &d.id, &entity_id).await {
        Ok(rows) => Json(EntityLinkList {
            items: rows
                .iter()
                .map(er_entities::entity_link::EntityLinkWire::from)
                .collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Steward+: remove a link (`DELETE /v1/orgs/{org}/datasets/{ds}/entity-links/{link_id}`).
///
/// Scoped by org in the statement itself, so a link id learned elsewhere
/// cannot delete another tenant's row even if this handler's org check were
/// ever loosened.
async fn delete_entity_link(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, link_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    delete_entity_link_with_audit(principal, state, (org, ds), link_id, None).await
}

async fn delete_entity_link_with_audit(
    principal: Principal,
    state: AppState,
    (org, ds): (String, String),
    link_id: String,
    staff_audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "entity links require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let deleted = match staff_audit {
        Some(audit) => {
            async {
                let tx = client.transaction().await?;
                let deleted = er_entities::entity_link::delete::by_id(&tx, &d.id, &link_id).await?;
                if deleted > 0 {
                    audit.record(&tx).await?;
                    tx.commit().await?;
                }
                Ok::<_, tokio_postgres::Error>(deleted)
            }
            .await
        }
        None => er_entities::entity_link::delete::by_id(&client, &d.id, &link_id).await,
    };
    match deleted {
        Ok(0) => detail_err(StatusCode::NOT_FOUND, "no such link"),
        Ok(_) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "entity.unlink",
                &json!({ "link_id": link_id }),
            )
            .await;
            // A JSON body, not 204: every other DELETE in this router answers
            // with one, and the BFF's `forward` parses the response — a bare
            // 204 reaches it as an empty body and throws "Unexpected end of
            // JSON input", which is a BFF crash rather than a failed delete.
            Json(EntityLinkDeleted { deleted: link_id }).into_response()
        }
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagApplyIn {
    subject_type: String,
    subject_id: String,
}

/// Steward+: apply or remove a tag
/// (`POST /v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/apply` and `.../unapply`).
///
/// Two routes onto one handler because the bodies and the checks are identical
/// and only the verb differs; `apply` is idempotent at the schema, so a repeat
/// is 204 rather than a duplicate row.
async fn apply_tag(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, tag_id)): Path<(String, String, String)>,
    Json(body): Json<TagApplyIn>,
) -> impl IntoResponse {
    tag_application(principal, state, (org, ds, tag_id), body, true, None).await
}

/// Steward+: remove a tag from a subject
/// (`POST /v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/unapply`).
async fn unapply_tag(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, tag_id)): Path<(String, String, String)>,
    Json(body): Json<TagApplyIn>,
) -> impl IntoResponse {
    tag_application(principal, state, (org, ds, tag_id), body, false, None).await
}

async fn tag_application(
    principal: Principal,
    state: AppState,
    (org, ds, tag_id): (String, String, String),
    body: TagApplyIn,
    apply: bool,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if !pg::is_tag_subject(&body.subject_type) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("subject_type must be one of {:?}", pg::TAG_SUBJECT_KINDS),
        );
    }
    if body.subject_id.trim().is_empty() {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "subject_id is required");
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "tags require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    // The tag's own guards, read from the row before writing. Existence first
    // (404) — which leaks nothing, since Viewer+ can list the whole vocabulary
    // — then the system/written-by-hand guard, then the per-tag role floor as
    // a 403 (the house rule: same-org, insufficient role).
    match pg::tag_by_id(&client, &org_row.id, &tag_id).await {
        Ok(Some(tag)) => {
            // A system tag is the platform's own mark; a human applying one by
            // hand forges provenance (a steward-marked `unmatch` reads
            // identically to the matcher's). The operator credential — what
            // the platform's writers authenticate as — is exempt. 422 rather
            // than 403: this is not a role floor, no role may cross it.
            if tag.kind == "system" && principal.role != Role::Operator {
                return detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!(
                        "{:?} is written by the platform, not applied by hand",
                        tag.name
                    ),
                );
            }
            match tag.apply_min_role.as_deref().map(Role::parse) {
                Some(Some(min)) => {
                    if principal.role != Role::Operator && principal.role < min {
                        return detail_err(
                            StatusCode::FORBIDDEN,
                            format!("tag {:?} requires {} role to apply", tag.name, min.as_str()),
                        );
                    }
                }
                // A floor the server cannot read is not a floor that lifts:
                // reachable only by writing the row directly (the API
                // validates, fresh stores CHECK it), so fail CLOSED with a
                // 500 — the data is broken, not the caller.
                Some(None) => {
                    return detail_err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("tag {:?} has an unreadable apply_min_role", tag.name),
                    );
                }
                None => {}
            }
        }
        // Unknown or retired: the writes below answer that (404), on apply as
        // "no such tag" and on unapply as "not applied to that subject".
        Ok(None) => {}
        Err(e) => return pg_err(e),
    }
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(error) => return pg_err(error),
    };
    let outcome = if apply {
        pg::apply_tag(
            &tx,
            &org_row.id,
            Some(&d.id),
            &tag_id,
            &body.subject_type,
            &body.subject_id,
            &principal.actor,
        )
        .await
    } else {
        pg::unapply_tag(&tx, &d.id, &tag_id, &body.subject_type, &body.subject_id).await
    };
    match outcome {
        // A JSON body rather than 204, for the reason `retire_tag` records.
        Ok(true) => {
            if let Err(error) = finish_tag_action(tx, audit).await {
                return pg_err(error);
            }
            if apply {
                Json(TagApplied { applied: true }).into_response()
            } else {
                Json(TagRemoved { removed: true }).into_response()
            }
        }
        // On apply this is "no such tag"; on unapply, "it was not applied".
        // Both are 404 on the thing the caller named.
        Ok(false) => detail_err(
            StatusCode::NOT_FOUND,
            if apply {
                "no such tag"
            } else {
                "that tag is not applied to that subject"
            },
        ),
        Err(e) => pg_err(e),
    }
}

/// The query parameters of `tag_subjects`.
#[derive(Debug, Clone, Default, Deserialize)]
struct TagSubjectsQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
    /// The subject kind (`entity`, `record`, …).
    subject_type: Option<String>,
}

/// Viewer+: what carries a tag (`GET /v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/subjects`).
async fn tag_subjects(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, tag_id)): Path<(String, String, String)>,
    Query(params): Query<TagSubjectsQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    if let Some(kind) = params.subject_type.as_ref()
        && !pg::is_tag_subject(kind)
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("subject_type must be one of {:?}", pg::TAG_SUBJECT_KINDS),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "tags require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let limit = read::parse_limit(params.limit.as_deref());
    match pg::subjects_for_tag(
        &client,
        &d.id,
        &tag_id,
        params.subject_type.as_deref(),
        limit,
    )
    .await
    {
        Ok(rows) => Json(TagSubjects {
            subjects: rows
                .iter()
                .map(er_entities::tagging::TaggingWire::from)
                .collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// The query parameters of `taggings_index`.
#[derive(Debug, Clone, Default, Deserialize)]
struct TaggingsIndexQuery {
    /// The subject kind (`entity`, `record`, …).
    subject_type: Option<String>,
}

/// Viewer+: every tagging of one subject kind in one dataset
/// (`GET /v1/orgs/{org}/datasets/{ds}/taggings?subject_type=entity`).
///
/// The bulk read an export prequeries: joining tags onto an exported page
/// per row would be one query per row, so the caller takes the whole set once
/// and joins client-side. Capped, with the cap+1 probe distinguishing "at the
/// cap" from "truncated at the cap" — truncation is reported in the envelope
/// (`truncated: true`) rather than exporting a subset that reads as complete.
async fn taggings_index(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Query(params): Query<TaggingsIndexQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    // The kind is required rather than defaulted: the only bulk caller today
    // wants entities, and a default would make a caller who forgot the param
    // believe it had everything.
    let Some(subject_type) = params.subject_type.as_deref() else {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "subject_type is required, one of {:?}",
                pg::TAG_SUBJECT_KINDS
            ),
        );
    };
    if !pg::is_tag_subject(subject_type) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("subject_type must be one of {:?}", pg::TAG_SUBJECT_KINDS),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "tags require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::taggings_for_dataset(&client, &d.id, subject_type, TAGGINGS_CAP as i64 + 1).await {
        Ok(rows) => {
            let truncated = rows.len() > TAGGINGS_CAP;
            let rows = if truncated {
                &rows[..TAGGINGS_CAP]
            } else {
                &rows[..]
            };
            Json(TaggingList {
                taggings: rows
                    .iter()
                    .map(er_entities::tagging::TaggingWire::from)
                    .collect(),
                truncated,
            })
            .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Admin+: delete a webhook (`DELETE /v1/orgs/{org}/webhooks/{webhook_id}`).
async fn delete_webhook(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, webhook_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "webhooks require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::delete_webhook(&client, &org_row.id, &webhook_id).await {
        Ok(deleted) => {
            if deleted {
                let _ = pg::audit(
                    &client,
                    &principal.actor,
                    Some(&org),
                    None,
                    "webhook.delete",
                    &json!({ "webhook_id": webhook_id }),
                )
                .await;
            }
            Json(Deleted { deleted }).into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// `POST /v1/orgs/{org}/connections`.
///
/// One body for every provider. Without `provider` it is the Salesforce
/// registration this route took before connections were generic (#1604), and
/// is answered in that route's original shape, so a client written against it
/// keeps working unchanged.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionIn {
    /// The handle, unique among the org's active connections.
    name: String,
    /// `s3` or `salesforce`. Omitted: a Salesforce registration in the
    /// original shape.
    #[serde(default)]
    provider: Option<String>,
    /// A human label; omitted, the app shows `name`.
    #[serde(default)]
    display_name: Option<String>,
    /// A subset of `ingress`, `egress`; omitted, everything the provider carries.
    #[serde(default)]
    directions: Option<Vec<String>>,
    /// The provider's non-secret settings. S3: `bucket`, `prefix`, `region` and
    /// `role_arn`. This system generates the `external_id` and answers it in
    /// the response; a body that supplies one is refused (422), because an id
    /// a caller can choose could be another customer's (#1767).
    /// Salesforce takes its settings as the top-level fields below.
    #[serde(default)]
    settings: Option<Value>,
    /// Salesforce: the My Domain base URL, https.
    #[serde(default)]
    instance_url: Option<String>,
    /// Salesforce: the connected app's consumer key.
    #[serde(default)]
    client_id: Option<String>,
    /// Salesforce: the connected app's consumer secret. Stored, never returned.
    #[serde(default)]
    client_secret: Option<String>,
    /// Salesforce: the OAuth flow; only `client_credentials`, the default.
    #[serde(default)]
    auth_kind: Option<String>,
    /// Salesforce: the REST API version segment, e.g. `v62.0`; defaulted.
    #[serde(default)]
    api_version: Option<String>,
}

/// `PATCH /v1/orgs/{org}/connections/{connection_id}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionPatchIn {
    /// A new label; an empty string clears it.
    #[serde(default)]
    display_name: Option<String>,
    /// A new direction list, validated against the provider and the
    /// connection's bindings.
    #[serde(default)]
    directions: Option<Vec<String>>,
    /// Replacement provider settings (s3 only), validated whole. The external
    /// id is kept, because the customer's trust policy names it; a body that
    /// names `external_id` is refused (422), even with the value held (#1767).
    /// There is no rotation: a fresh id is a new connection.
    #[serde(default)]
    settings: Option<Value>,
}

/// One connection, without its credentials.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct ConnectionItem {
    id: String,
    name: String,
    /// Salesforce only (`null` otherwise): the My Domain URL. The listing
    /// served exactly these Salesforce fields before connections were
    /// generic, so they stay where its clients read them; `settings` carries
    /// them too.
    instance_url: Option<String>,
    /// Salesforce only: the OAuth flow.
    auth_kind: Option<String>,
    /// Salesforce only: the REST version segment.
    api_version: Option<String>,
    active: bool,
    /// The human label, when one was given.
    display_name: Option<String>,
    /// `s3` or `salesforce`.
    provider: String,
    /// What this connection may carry: `ingress`, `egress` or both.
    directions: Vec<String>,
    /// The provider's non-secret settings. Never a credential.
    settings: Value,
    /// When `POST …/test` last ran.
    last_checked_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Whether it succeeded.
    last_check_ok: Option<bool>,
    /// What it found.
    last_check_detail: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
}

/// `POST /v1/orgs/{org}/connections/{connection_id}/test`: what the test found.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct ConnectionTested {
    id: String,
    ok: bool,
    /// What happened, in words: statuses and error classes, never a
    /// credential or a raw provider response.
    detail: String,
}

/// `GET /v1/orgs/{org}/connections/aws-principal`: who an S3 connection's
/// role must trust. The trust policy allows `sts:AssumeRole` to `principal`
/// when `sts:ExternalId` equals the connection's `external_id` and
/// `aws:PrincipalArn` is like `principal_arn_like`.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct AwsPrincipalItem {
    /// The trust policy's `Principal.AWS`: this deployment's AWS account, as
    /// `arn:aws:iam::<account>:root`.
    principal: String,
    /// The `aws:PrincipalArn` the trust policy accepts (`ArnLike`): only this
    /// deployment's own roles in that account, e.g.
    /// `arn:aws:iam::<account>:role/er-prod-*`.
    principal_arn_like: String,
}

/// The REST version a Salesforce connection gets when the caller does not pin one.
const DEFAULT_SF_API_VERSION: &str = "v62.0";

impl ConnectionItem {
    /// The API form of `row`. `sf` is its provider-detail row when the
    /// connection is Salesforce; its settings are read from there, never
    /// stored twice.
    fn from_rows(
        row: &er_entities::connection::Connection,
        sf: Option<&pg::SalesforceConnectionRow>,
    ) -> Self {
        let directions = row
            .directions
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|d| d.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let settings = match sf {
            Some(s) => {
                connections::salesforce_settings(&s.instance_url, &s.auth_kind, &s.api_version)
            }
            None => row.settings.clone(),
        };
        Self {
            id: row.id.clone(),
            name: row.name.clone(),
            instance_url: sf.map(|s| s.instance_url.clone()),
            auth_kind: sf.map(|s| s.auth_kind.clone()),
            api_version: sf.map(|s| s.api_version.clone()),
            active: row.active,
            display_name: row.display_name.clone(),
            provider: row.provider.clone(),
            directions,
            settings,
            last_checked_at: row.last_checked_at,
            last_check_ok: row.last_check_ok,
            last_check_detail: row.last_check_detail.clone(),
            created_at: row.created_at,
        }
    }
}

/// One org's connection by id, with its Salesforce detail, or the 404 a
/// missing — or another org's — id gets.
async fn connection_or_404(
    client: &tokio_postgres::Client,
    org_row: &pg::OrgDetail,
    connection_id: &str,
) -> Result<
    (
        er_entities::connection::Connection,
        Option<pg::SalesforceConnectionRow>,
    ),
    Box<axum::response::Response>,
> {
    let row = match pg::get_connection(client, &org_row.id, connection_id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return Err(Box::new(detail_err(
                StatusCode::NOT_FOUND,
                format!("no connection '{connection_id}' in org '{}'", org_row.name),
            )));
        }
        Err(e) => return Err(Box::new(pg_err(e))),
    };
    let sf = match row.salesforce_connection_id.as_deref() {
        None => None,
        Some(_) => match pg::list_salesforce_connections(client, &org_row.id).await {
            Ok(rows) => rows.into_iter().find(|s| s.id == row.id),
            Err(e) => return Err(Box::new(pg_err(e))),
        },
    };
    Ok((row, sf))
}

/// One Salesforce connection, without its credentials: the answer to the
/// Salesforce registration body this route took before connections were
/// generic, kept exactly so a client written against it sees no change.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct SalesforceConnectionItem {
    id: String,
    name: String,
    instance_url: String,
    auth_kind: String,
    api_version: String,
    active: bool,
}

impl From<&pg::SalesforceConnectionRow> for SalesforceConnectionItem {
    fn from(c: &pg::SalesforceConnectionRow) -> Self {
        Self {
            id: c.id.clone(),
            name: c.name.clone(),
            instance_url: c.instance_url.clone(),
            auth_kind: c.auth_kind.clone(),
            api_version: c.api_version.clone(),
            active: c.active,
        }
    }
}

/// A validated registration, ready to write.
enum NewConnection {
    S3(connections::S3Settings),
    Salesforce {
        instance_url: String,
        client_id: String,
        client_secret: String,
        auth_kind: String,
        api_version: String,
    },
}

/// Validate a registration body for `provider` without touching the
/// database. Each provider's fields are refused on the other, so a body that
/// mixes them fails loudly instead of half-applying.
async fn validate_new_connection(
    provider: connections::Provider,
    body: &ConnectionIn,
) -> Result<NewConnection, Box<axum::response::Response>> {
    let unprocessable = |msg: String| Box::new(detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg));
    match provider {
        connections::Provider::S3 => {
            let salesforce_fields = [
                ("instance_url", body.instance_url.is_some()),
                ("client_id", body.client_id.is_some()),
                ("client_secret", body.client_secret.is_some()),
                ("auth_kind", body.auth_kind.is_some()),
                ("api_version", body.api_version.is_some()),
            ];
            if let Some((field, _)) = salesforce_fields.iter().find(|(_, set)| *set) {
                return Err(unprocessable(format!(
                    "{field} is a salesforce field; an s3 connection takes bucket, prefix, \
                     region, role_arn and external_id under settings, and no credential"
                )));
            }
            let Some(settings) = &body.settings else {
                return Err(unprocessable(
                    "settings is required for an s3 connection (bucket, region, role_arn)".into(),
                ));
            };
            connections::s3_settings(settings, None)
                .map(NewConnection::S3)
                .map_err(unprocessable)
        }
        connections::Provider::Salesforce => {
            if body.settings.is_some() {
                return Err(unprocessable(
                    "a salesforce connection takes instance_url, client_id, client_secret, \
                     auth_kind and api_version at the top level, not under settings"
                        .into(),
                ));
            }
            let mut required = Vec::new();
            for (field, value) in [
                ("instance_url", &body.instance_url),
                ("client_id", &body.client_id),
                ("client_secret", &body.client_secret),
            ] {
                match value.as_deref().map(str::trim) {
                    Some(v) if !v.is_empty() => required.push(v.to_string()),
                    _ => return Err(unprocessable(format!("{field} is required"))),
                }
            }
            let auth_kind = body
                .auth_kind
                .clone()
                .unwrap_or_else(|| "client_credentials".to_string());
            if auth_kind != "client_credentials" {
                return Err(unprocessable(format!(
                    "auth_kind {auth_kind:?} is not supported; the extract job is headless, so \
                     only client_credentials is"
                )));
            }
            let api_version = body
                .api_version
                .clone()
                .unwrap_or_else(|| DEFAULT_SF_API_VERSION.to_string());
            if !api_version
                .strip_prefix('v')
                .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.'))
            {
                return Err(unprocessable(format!(
                    "api_version {api_version:?} is not a version segment like v62.0"
                )));
            }
            // The outbound-URL guard: the extract pod will POST this
            // tenant-supplied URL with credentials attached, so an internal or
            // metadata address is refused before it reaches the table. The
            // work-order resolver and the connection test re-check, because
            // DNS can change.
            if let Err(rejection) = urlguard::check(&required[0], urlguard::Egress::Guarded).await {
                return Err(unprocessable(rejection.to_string()));
            }
            let mut required = required.into_iter();
            Ok(NewConnection::Salesforce {
                instance_url: required.next().unwrap_or_default(),
                client_id: required.next().unwrap_or_default(),
                client_secret: required.next().unwrap_or_default(),
                auth_kind,
                api_version,
            })
        }
    }
}

/// Admin+: register a connection (`POST /v1/orgs/{org}/connections`).
///
/// One route for every provider. A body without `provider` is the Salesforce
/// registration this route took before connections were generic, answered in
/// that original shape; a body naming its provider is answered with the
/// connection. A credential is stored and never returned by any endpoint — not
/// even this one's 201 (the caller already holds it; an echo would be one more
/// place it lands). An S3 connection holds no credential at all: this system
/// assumes the customer's role with the external id the 201 shows.
async fn create_connection(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<ConnectionIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "name is required");
    }
    let original_shape = body.provider.is_none();
    let provider = match body.provider.as_deref().map(connections::Provider::parse) {
        None => connections::Provider::Salesforce,
        Some(Ok(p)) => p,
        Some(Err(msg)) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg),
    };
    let directions = match connections::directions(provider, body.directions.as_deref()) {
        Ok(d) => d,
        Err(msg) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg),
    };
    let display_name = body
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let new = match validate_new_connection(provider, &body).await {
        Ok(n) => n,
        Err(r) => return *r,
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "connections require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    match pg::list_connections(&client, &org_row.id).await {
        Ok(rows) if rows.iter().any(|c| c.name == name) => {
            return detail_err(
                StatusCode::CONFLICT,
                format!("a connection named {name:?} already exists"),
            );
        }
        Ok(_) => {}
        Err(e) => return pg_err(e),
    }
    let _ = pg::set_actor(&client, &principal.actor).await;
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(e) => return pg_err(e),
    };
    let directions_json = json!(directions);
    let created = match &new {
        NewConnection::Salesforce {
            instance_url,
            client_id,
            client_secret,
            auth_kind,
            api_version,
        } => {
            let id = pg::create_salesforce_connection(
                &tx,
                &org_row.id,
                &name,
                instance_url,
                auth_kind,
                client_id,
                client_secret,
                api_version,
            )
            .await;
            // The detail insert wrote the provider defaults; apply what the
            // caller chose, in the same transaction.
            match id {
                Ok(id) => er_entities::connection::update::patch(
                    &tx,
                    display_name.as_deref(),
                    &directions_json,
                    &json!({}),
                    &org_row.id,
                    &id,
                )
                .await
                .map(|_| id),
                Err(e) => Err(e),
            }
        }
        NewConnection::S3(settings) => {
            pg::create_connection(
                &tx,
                &org_row.id,
                &name,
                display_name.as_deref(),
                provider,
                &directions_json,
                &settings.to_json(),
            )
            .await
        }
    };
    let connection_id = match created {
        Ok(id) => id,
        // The active-name check above passed, so this is either a concurrent
        // registration of the same name or, for Salesforce, the detail
        // table's own (org, name) unique: a RETIRED Salesforce connection
        // still holds the name there.
        Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => {
            let why = match provider {
                connections::Provider::Salesforce => {
                    "the name is taken, possibly by a retired Salesforce connection"
                }
                connections::Provider::S3 => "the name is taken",
            };
            return detail_err(
                StatusCode::CONFLICT,
                format!("{why}: choose another than {name:?}"),
            );
        }
        Err(e) => return pg_err(e),
    };
    if let Err(e) = tx.commit().await {
        return pg_err(e);
    }
    // The audit detail names the connection and where it points — never a
    // credential, the key.issue rule.
    let target = match &new {
        NewConnection::Salesforce { instance_url, .. } => json!({ "instance_url": instance_url }),
        NewConnection::S3(s) => json!({ "location": s.location(), "role_arn": s.role_arn }),
    };
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "connection.create",
        &json!({
            "connection_id": connection_id,
            "name": name,
            "provider": provider.as_str(),
            "target": target,
        }),
    )
    .await;
    if original_shape
        && let NewConnection::Salesforce {
            instance_url,
            auth_kind,
            api_version,
            ..
        } = new
    {
        return (
            StatusCode::CREATED,
            Json(SalesforceConnectionItem {
                id: connection_id,
                name,
                instance_url,
                auth_kind,
                api_version,
                active: true,
            }),
        )
            .into_response();
    }
    match connection_or_404(&client, &org_row, &connection_id).await {
        Ok((row, sf)) => (
            StatusCode::CREATED,
            Json::<ConnectionItem>(ConnectionItem::from_rows(&row, sf.as_ref())),
        )
            .into_response(),
        Err(r) => *r,
    }
}

/// Viewer+: list an org's active connections, every provider
/// (`GET /v1/orgs/{org}/connections`). Credentials are never listed.
async fn connections_index(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "connections require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let details: std::collections::HashMap<String, pg::SalesforceConnectionRow> =
        match pg::list_salesforce_connections(&client, &org_row.id).await {
            Ok(rows) => rows.into_iter().map(|r| (r.id.clone(), r)).collect(),
            Err(e) => return pg_err(e),
        };
    match pg::list_connections(&client, &org_row.id).await {
        Ok(rows) => Json::<Vec<ConnectionItem>>(
            rows.iter()
                .map(|r| ConnectionItem::from_rows(r, details.get(&r.id)))
                .collect(),
        )
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Viewer+: the AWS principal an S3 connection's role must trust
/// (`GET /v1/orgs/{org}/connections/aws-principal`).
///
/// This system reads an S3 connection's bucket by assuming the customer's
/// role with the connection's external id. The role's trust policy allows
/// `sts:AssumeRole` to `principal` (this deployment's AWS account) on two
/// conditions: `sts:ExternalId` equals the connection's `external_id`, and
/// `aws:PrincipalArn` is like `principal_arn_like` (only this deployment's
/// own roles). With those three values a trust policy can be written from the
/// API alone. 503 when this deployment is not configured to assume a
/// customer's role: an S3 connection there cannot be tested or used, and no
/// account is guessed.
async fn connections_aws_principal(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    match &state.aws_principal {
        Ok(Some(aws)) => Json(AwsPrincipalItem {
            principal: aws.principal.clone(),
            principal_arn_like: aws.principal_arn_like.clone(),
        })
        .into_response(),
        Ok(None) => detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!(
                "this deployment is not configured to assume a customer's role ({} is unset), \
                 so an S3 connection here cannot be tested or used",
                connections::AWS_PRINCIPAL_ENV
            ),
        ),
        Err(why) => detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("this deployment's AWS principal is misconfigured: {why}"),
        ),
    }
}

/// Viewer+: one connection (`GET /v1/orgs/{org}/connections/{connection_id}`),
/// including its last test's outcome. 404 when absent, retired or another
/// org's.
async fn connection_detail(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "connections require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    match connection_or_404(&client, &org_row, &connection_id).await {
        Ok((row, sf)) => {
            Json::<ConnectionItem>(ConnectionItem::from_rows(&row, sf.as_ref())).into_response()
        }
        Err(r) => *r,
    }
}

/// Admin+: change a connection's label, directions or — for S3 — settings
/// (`PATCH /v1/orgs/{org}/connections/{connection_id}`). The result is
/// validated whole. A Salesforce connection's URL and credential are fixed at
/// registration: changing them is registering a new connection.
async fn patch_connection(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
    Json(body): Json<ConnectionPatchIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "connections require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let (row, _) = match connection_or_404(&client, &org_row, &connection_id).await {
        Ok(found) => found,
        Err(r) => return *r,
    };
    let provider = match connections::Provider::parse(&row.provider) {
        Ok(p) => p,
        Err(msg) => return detail_err(StatusCode::CONFLICT, msg),
    };
    let display_name = match body.display_name.as_deref().map(str::trim) {
        None => row.display_name.clone(),
        Some("") => None,
        Some(label) => Some(label.to_string()),
    };
    let directions = match &body.directions {
        None => row.directions.clone(),
        Some(requested) => match connections::directions(provider, Some(requested)) {
            Ok(d) => {
                // A direction a binding uses cannot be dropped from under it.
                let bound = match er_entities::dataset_binding::read::by_connection(
                    &client,
                    &org_row.id,
                    &connection_id,
                )
                .await
                {
                    Ok(b) => b,
                    Err(e) => return pg_err(e),
                };
                if let Some(b) = bound.iter().find(|b| !d.contains(&b.direction)) {
                    return detail_err(
                        StatusCode::CONFLICT,
                        format!(
                            "binding {} uses this connection for {}; remove it before dropping \
                             that direction",
                            b.id, b.direction
                        ),
                    );
                }
                json!(d)
            }
            Err(msg) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg),
        },
    };
    let settings = match (provider, &body.settings) {
        (_, None) => row.settings.clone(),
        (connections::Provider::S3, Some(_))
            if row.settings.get("identity").and_then(Value::as_str) == Some("host") =>
        {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "this connection was generated from the operator's S3 ingest configuration \
                 and reads with this system's own identity; register a connection with your \
                 own role instead",
            );
        }
        (connections::Provider::S3, Some(raw)) => {
            let previous = row.settings.get("external_id").and_then(Value::as_str);
            match connections::s3_settings(raw, previous) {
                Ok(s) => s.to_json(),
                Err(msg) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg),
            }
        }
        (connections::Provider::Salesforce, Some(_)) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "a Salesforce connection's instance URL and credential are fixed at \
                 registration; register a new connection to change them",
            );
        }
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    if let Err(e) = er_entities::connection::update::patch(
        &client,
        display_name.as_deref(),
        &directions,
        &settings,
        &org_row.id,
        &connection_id,
    )
    .await
    {
        return pg_err(e);
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "connection.update",
        &json!({
            "connection_id": connection_id,
            "display_name": body.display_name.is_some(),
            "directions": body.directions.is_some(),
            "settings": body.settings.is_some(),
        }),
    )
    .await;
    match connection_or_404(&client, &org_row, &connection_id).await {
        Ok((row, sf)) => {
            Json::<ConnectionItem>(ConnectionItem::from_rows(&row, sf.as_ref())).into_response()
        }
        Err(r) => *r,
    }
}

/// Admin+: test a connection (`POST /v1/orgs/{org}/connections/{connection_id}/test`)
/// and record the outcome as its health.
///
/// S3: the regional endpoint passes the outbound-URL guard, this system
/// assumes the customer's role with the external id, and lists one page of
/// the prefix. Salesforce: the instance URL passes the guard and the
/// client-credentials pair is exchanged for a token, which is discarded. The
/// outcome is a sentence built from statuses and error classes; it never
/// carries a credential.
async fn test_connection(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "connections require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let (row, _) = match connection_or_404(&client, &org_row, &connection_id).await {
        Ok(found) => found,
        Err(r) => return *r,
    };
    let outcome = match connections::Provider::parse(&row.provider) {
        Ok(connections::Provider::S3) => match connections::s3_settings_stored(&row.settings) {
            // An id a caller chose, or one another connection holds, is
            // refused before anything leaves the process (#1767).
            Ok(settings) => match pg::assume_refusal(&client, &settings).await {
                Ok(Some(refusal)) => connections::CheckOutcome {
                    ok: false,
                    detail: refusal,
                },
                Ok(None) => connections::check_s3(&settings).await,
                Err(e) => return pg_err(e),
            },
            Err(msg) => connections::CheckOutcome {
                ok: false,
                detail: format!("the stored settings are invalid: {msg}"),
            },
        },
        Ok(connections::Provider::Salesforce) => {
            match pg::salesforce_connection_credential(&client, &org_row.id, &row.id).await {
                Ok(Some(c)) => {
                    connections::check_salesforce(salesforce::Connection {
                        instance_url: c.instance_url,
                        client_id: c.client_id,
                        client_secret: c.client_secret,
                        api_version: c.api_version,
                    })
                    .await
                }
                Ok(None) => connections::CheckOutcome {
                    ok: false,
                    detail: "the Salesforce credential no longer exists".to_string(),
                },
                Err(e) => return pg_err(e),
            }
        }
        Err(msg) => connections::CheckOutcome {
            ok: false,
            detail: msg,
        },
    };
    if let Err(e) = er_entities::connection::update::record_check(
        &client,
        outcome.ok,
        &outcome.detail,
        &org_row.id,
        &connection_id,
    )
    .await
    {
        return pg_err(e);
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "connection.test",
        &json!({ "connection_id": connection_id, "ok": outcome.ok }),
    )
    .await;
    Json(ConnectionTested {
        id: connection_id,
        ok: outcome.ok,
        detail: outcome.detail,
    })
    .into_response()
}

/// Admin+: retire a connection
/// (`DELETE /v1/orgs/{org}/connections/{connection_id}`). Soft, like webhooks:
/// cursors and past jobs reference the id, and a queued extract against it
/// fails with "no longer exists" rather than resolving a dangling credential.
/// Refused with a 409 naming them while anything still pulls through it.
async fn delete_connection(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, connection_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "connections require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    match pg::connection_usages(&client, &org_row.id, &connection_id).await {
        Ok(uses) if !uses.is_empty() => {
            return detail_err(
                StatusCode::CONFLICT,
                format!(
                    "connection {connection_id} is in use by {}; remove those first",
                    uses.join("; ")
                ),
            );
        }
        Ok(_) => {}
        Err(e) => return pg_err(e),
    }
    let _ = pg::set_actor(&client, &principal.actor).await;
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(e) => return pg_err(e),
    };
    let deleted = match pg::delete_connection(&tx, &org_row.id, &connection_id).await {
        Ok(d) => d,
        Err(e) => return pg_err(e),
    };
    if let Err(e) = tx.commit().await {
        return pg_err(e);
    }
    if deleted {
        let _ = pg::audit(
            &client,
            &principal.actor,
            Some(&org),
            None,
            "connection.delete",
            &json!({ "connection_id": connection_id }),
        )
        .await;
    }
    Json(Deleted { deleted }).into_response()
}

/// `POST /v1/orgs/{org}/datasets/{ds}/bindings`.
///
/// A source (`direction: ingress`) names `source`, `read` and `cadence`; a
/// destination (`direction: egress`) names `result_kinds`, `format`,
/// `trigger` and optionally `path_template`. A field of the other direction
/// is refused, so a body that mixes them fails loudly.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingIn {
    /// The connection the data moves through (`GET /v1/orgs/{org}/connections`).
    connection_id: String,
    /// `ingress` (a source feeding the dataset) or `egress` (a destination).
    direction: String,
    /// Source: the published config source this binding feeds.
    #[serde(default)]
    source: Option<String>,
    /// Source: what to read. Salesforce: `object`, and optionally `where`,
    /// `mode`, `exclude_converted_leads`. S3: optionally `key_pattern`
    /// (default `{source}/*.csv`).
    #[serde(default)]
    read: Option<Value>,
    /// Source: a 5-field cron, or `continuous` (object storage only).
    #[serde(default)]
    cadence: Option<String>,
    /// Destination: any of `golden`, `duplicates`, `lineage`, `entity_events`.
    #[serde(default)]
    result_kinds: Option<Vec<String>>,
    /// Destination: `csv`, `jsonl` or `parquet`.
    #[serde(default)]
    format: Option<String>,
    /// Destination: `after_run`, or a 5-field cron.
    #[serde(default)]
    trigger: Option<String>,
    /// Destination: the key under the connection's prefix; must contain
    /// `{run_id}`. Default `{dataset}/{run_id}/{kind}.{format}`.
    #[serde(default)]
    path_template: Option<String>,
}

/// `PATCH /v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}`: the fields
/// that may change. The connection, direction and source are the binding's
/// identity; a different one is a new binding.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingPatchIn {
    /// Source: a replacement read spec, validated whole.
    #[serde(default)]
    read: Option<Value>,
    /// Source: a new cadence.
    #[serde(default)]
    cadence: Option<String>,
    /// Destination: new result kinds.
    #[serde(default)]
    result_kinds: Option<Vec<String>>,
    /// Destination: a new format.
    #[serde(default)]
    format: Option<String>,
    /// Destination: a new trigger.
    #[serde(default)]
    trigger: Option<String>,
    /// Destination: a new path template.
    #[serde(default)]
    path_template: Option<String>,
}

/// One binding of a dataset.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct BindingItem {
    id: String,
    /// The dataset, by name.
    dataset: String,
    connection_id: String,
    /// The connection's provider: `s3` or `salesforce`.
    provider: String,
    /// `ingress` or `egress`.
    direction: String,
    /// Source: the config source fed.
    source: Option<String>,
    /// Source: what is read.
    read: Option<Value>,
    /// Source: the cron, or `continuous`.
    cadence: Option<String>,
    /// Source: the `extract` schedule a cron cadence owns.
    schedule_id: Option<String>,
    /// Destination: the result kinds delivered.
    result_kinds: Option<Vec<String>>,
    /// Destination: the file format.
    format: Option<String>,
    /// Destination: `after_run` or a cron.
    trigger: Option<String>,
    /// Destination: the key template under the connection's prefix.
    path_template: Option<String>,
    /// Destination: how its most recent delivery went (#1607), or null when
    /// it has delivered nothing yet. The journal is
    /// `GET …/bindings/{binding_id}/deliveries`.
    last_delivery: Option<LastDelivery>,
    created_at: chrono::DateTime<chrono::Utc>,
}

/// A destination's most recent delivery, summarised over its result kinds.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct LastDelivery {
    /// The run delivered.
    run_id: String,
    /// `sent` when every kind reached the destination, `failed` when any did
    /// not, `queued` while a delivery job is on its way.
    state: String,
    /// The kinds delivered.
    sent: Vec<String>,
    /// The kinds not delivered, each with why: `access`, `transient`,
    /// `conflict`, `precondition` or `internal`.
    failed: Vec<DeliveryFailureSummary>,
    /// When the journal last changed for this run.
    #[schema(value_type = String)]
    at: chrono::DateTime<chrono::Utc>,
}

/// One kind a delivery did not deliver.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
struct DeliveryFailureSummary {
    kind: String,
    error_class: Option<String>,
}

/// Every destination's last delivery on a dataset, by binding id.
async fn last_deliveries(
    client: &tokio_postgres::Client,
    dataset_id: &str,
) -> Result<std::collections::HashMap<String, LastDelivery>, tokio_postgres::Error> {
    let mut out: std::collections::HashMap<String, LastDelivery> = std::collections::HashMap::new();
    for row in er_entities::result_delivery::read::latest_by_binding(client, dataset_id).await? {
        let entry = out
            .entry(row.dataset_binding_id.clone())
            .or_insert_with(|| LastDelivery {
                run_id: row.run_id.clone(),
                state: "sent".to_string(),
                sent: Vec::new(),
                failed: Vec::new(),
                at: row.updated_at,
            });
        entry.at = entry.at.max(row.updated_at);
        match row.state.as_str() {
            "sent" => entry.sent.push(row.kind),
            "failed" => {
                entry.state = "failed".to_string();
                entry.failed.push(DeliveryFailureSummary {
                    kind: row.kind,
                    error_class: row.error_class,
                });
            }
            _ => {
                if entry.state != "failed" {
                    entry.state = "queued".to_string();
                }
            }
        }
    }
    Ok(out)
}

impl BindingItem {
    fn from_row(
        row: &er_entities::dataset_binding::DatasetBinding,
        dataset: &str,
        provider: &str,
        last_delivery: Option<LastDelivery>,
    ) -> Self {
        Self {
            id: row.id.clone(),
            dataset: dataset.to_string(),
            connection_id: row.connection_id.clone(),
            provider: provider.to_string(),
            direction: row.direction.clone(),
            source: row.source.clone(),
            read: row.read_spec.clone(),
            cadence: row.cadence.clone(),
            schedule_id: row.schedule_id.clone(),
            result_kinds: row
                .result_kinds
                .as_ref()
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|k| k.as_str().map(str::to_string))
                        .collect()
                }),
            format: row.format.clone(),
            trigger: row.delivery_trigger.clone(),
            path_template: row.path_template.clone(),
            last_delivery,
            created_at: row.created_at,
        }
    }
}

/// A binding validated against its dataset's published config and its
/// connection, ready to write.
struct ValidBinding {
    source: Option<String>,
    read_spec: Option<Value>,
    cadence: Option<String>,
    /// The schedule a cron binding owns: an `extract` for a Salesforce source,
    /// a `deliver` for a destination (#1607).
    schedule: Option<OwnedSchedule>,
    result_kinds: Option<Value>,
    format: Option<String>,
    trigger: Option<String>,
    path_template: Option<String>,
}

/// The schedule a binding on a cron owns, written and removed with it.
struct OwnedSchedule {
    kind: &'static str,
    params: Value,
    cron: String,
}

/// The fields of a binding, whichever request carried them.
struct BindingFields<'a> {
    source: Option<&'a str>,
    read: Option<&'a Value>,
    cadence: Option<&'a str>,
    result_kinds: Option<&'a [String]>,
    format: Option<&'a str>,
    trigger: Option<&'a str>,
    path_template: Option<&'a str>,
}

/// Validate a binding's fields for `direction` on `connection`, against the
/// dataset's published `config`. Every refusal is a 422 naming what is wrong.
fn validate_binding(
    binding_id: &str,
    direction: &str,
    connection: &er_entities::connection::Connection,
    config: &er_config::Config,
    f: &BindingFields<'_>,
) -> Result<ValidBinding, String> {
    let provider = connections::Provider::parse(&connection.provider)?;
    let carries = connection
        .directions
        .as_array()
        .is_some_and(|d| d.iter().any(|x| x.as_str() == Some(direction)));
    if !carries {
        return Err(format!(
            "connection '{}' does not carry {direction}; its directions are {}",
            connection.name, connection.directions
        ));
    }
    match direction {
        "ingress" => {
            for (field, set) in [
                ("result_kinds", f.result_kinds.is_some()),
                ("format", f.format.is_some()),
                ("trigger", f.trigger.is_some()),
                ("path_template", f.path_template.is_some()),
            ] {
                if set {
                    return Err(format!(
                        "{field} is a destination field; a source takes source, read and cadence"
                    ));
                }
            }
            let Some(source) = f.source.map(str::trim).filter(|s| !s.is_empty()) else {
                return Err("source is required for an ingress binding".to_string());
            };
            match config.sources.get(source) {
                None => {
                    let known: Vec<&str> = config.sources.keys().map(String::as_str).collect();
                    return Err(format!(
                        "source '{source}' is not in the dataset's published config (it declares {})",
                        if known.is_empty() {
                            "no sources".to_string()
                        } else {
                            known.join(", ")
                        }
                    ));
                }
                Some(spec) if spec.columns.is_empty() => {
                    return Err(format!(
                        "source '{source}' maps no columns in the published config; map it before binding it"
                    ));
                }
                Some(_) => {}
            }
            let Some(cadence) = f.cadence else {
                return Err(
                    "cadence is required for an ingress binding: a cron, or continuous".to_string(),
                );
            };
            let cadence = bindings::cadence(provider, cadence)?;
            let (read_spec, extract_params) = match provider {
                connections::Provider::Salesforce => {
                    let (spec, params) =
                        bindings::salesforce_read_spec(f.read, &connection.id, source, binding_id)?;
                    (spec, Some(params))
                }
                connections::Provider::S3 => (bindings::s3_read_spec(f.read, source)?, None),
            };
            Ok(ValidBinding {
                source: Some(source.to_string()),
                read_spec: Some(read_spec),
                schedule: (cadence != bindings::CONTINUOUS)
                    .then_some(extract_params)
                    .flatten()
                    .map(|params| OwnedSchedule {
                        kind: "extract",
                        params,
                        cron: cadence.clone(),
                    }),
                cadence: Some(cadence),
                result_kinds: None,
                format: None,
                trigger: None,
                path_template: None,
            })
        }
        "egress" => {
            for (field, set) in [
                ("source", f.source.is_some()),
                ("read", f.read.is_some()),
                ("cadence", f.cadence.is_some()),
            ] {
                if set {
                    return Err(format!(
                        "{field} is a source field; a destination takes result_kinds, format, trigger and path_template"
                    ));
                }
            }
            if provider != connections::Provider::S3 {
                return Err(format!(
                    "a {} connection cannot be a file destination; Salesforce writeback is \
                     configured through writeback policies",
                    provider.as_str()
                ));
            }
            let kinds = bindings::result_kinds(f.result_kinds.unwrap_or_default())?;
            let Some(format) = f.format else {
                return Err(
                    "format is required for an egress binding: csv, jsonl or parquet".to_string(),
                );
            };
            let format = bindings::format(format)?;
            bindings::kinds_in_format(&kinds, &format)?;
            let Some(trigger) = f.trigger else {
                return Err(
                    "trigger is required for an egress binding: after_run, or a cron".to_string(),
                );
            };
            let trigger = bindings::trigger(trigger)?;
            let template = bindings::path_template(
                f.path_template.unwrap_or(bindings::DEFAULT_PATH_TEMPLATE),
                &kinds,
            )?;
            Ok(ValidBinding {
                source: None,
                read_spec: None,
                cadence: None,
                // A cron destination owns one `deliver` schedule; `after_run`
                // rides the run's settle instead.
                schedule: (trigger != bindings::AFTER_RUN).then(|| OwnedSchedule {
                    kind: result_delivery::KIND,
                    params: result_delivery::schedule_params(binding_id),
                    cron: trigger.clone(),
                }),
                result_kinds: Some(json!(kinds)),
                format: Some(format),
                trigger: Some(trigger),
                path_template: Some(template),
            })
        }
        other => Err(format!("direction {other:?} is neither ingress nor egress")),
    }
}

/// Admin+: attach a connection to a dataset
/// (`POST /v1/orgs/{org}/datasets/{ds}/bindings`).
///
/// Validated before anything is saved: the connection is this org's (another
/// org's id is a 404) and carries the direction; a source is in the dataset's
/// published config and maps columns; a Salesforce read spec parses the way
/// its extract jobs will. A source on a cron owns one `extract` schedule,
/// written in the same transaction — the cadence rides on the existing
/// scheduler, never a second one.
async fn create_binding(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<BindingIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "bindings require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "bind a connection") {
        return *r;
    }
    let connection = match pg::get_connection(&client, &org_row.id, &body.connection_id).await {
        Ok(Some(c)) => c,
        Ok(None) => {
            return detail_err(
                StatusCode::NOT_FOUND,
                format!("no connection '{}' in org '{org}'", body.connection_id),
            );
        }
        Err(e) => return pg_err(e),
    };
    let config = match dataset_active_config(&client, &d).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let binding_id = er_ids::new_v7();
    let valid = match validate_binding(
        &binding_id,
        &body.direction,
        &connection,
        &config,
        &BindingFields {
            source: body.source.as_deref(),
            read: body.read.as_ref(),
            cadence: body.cadence.as_deref(),
            result_kinds: body.result_kinds.as_deref(),
            format: body.format.as_deref(),
            trigger: body.trigger.as_deref(),
            path_template: body.path_template.as_deref(),
        },
    ) {
        Ok(v) => v,
        Err(msg) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg),
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(e) => return pg_err(e),
    };
    let schedule_id = match &valid.schedule {
        Some(owned) => {
            let id = er_ids::new_v7();
            if let Err(e) = er_entities::schedule::create::for_binding(
                &tx,
                &id,
                &org_row.id,
                &d.id,
                owned.kind,
                &owned.params,
                &owned.cron,
            )
            .await
            {
                return pg_err(e);
            }
            Some(id)
        }
        None => None,
    };
    let created = er_entities::dataset_binding::create::create(
        &tx,
        &binding_id,
        &org_row.id,
        &d.id,
        &connection.id,
        &body.direction,
        valid.source.as_deref(),
        valid.read_spec.as_ref(),
        valid.cadence.as_deref(),
        schedule_id.as_deref(),
        valid.result_kinds.as_ref(),
        valid.format.as_deref(),
        valid.trigger.as_deref(),
        valid.path_template.as_deref(),
    )
    .await;
    match created {
        Ok(_) => {}
        Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => {
            return detail_err(
                StatusCode::CONFLICT,
                format!(
                    "source '{}' already has a binding; one binding feeds a source",
                    valid.source.as_deref().unwrap_or_default()
                ),
            );
        }
        Err(e) => return pg_err(e),
    }
    if let Err(e) = tx.commit().await {
        return pg_err(e);
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        Some(&d.name),
        "binding.create",
        &json!({
            "binding_id": binding_id,
            "connection_id": connection.id,
            "direction": body.direction,
            "source": valid.source,
            "schedule_id": schedule_id,
        }),
    )
    .await;
    match er_entities::dataset_binding::read::by_id(&client, &d.id, &binding_id).await {
        Ok(rows) => match rows.first() {
            Some(row) => (
                StatusCode::CREATED,
                Json::<BindingItem>(BindingItem::from_row(
                    row,
                    &d.name,
                    &connection.provider,
                    None,
                )),
            )
                .into_response(),
            None => detail_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the binding was not read back",
            ),
        },
        Err(e) => pg_err(e),
    }
}

/// The provider of each of the org's connections, for listing bindings.
async fn connection_providers(
    client: &tokio_postgres::Client,
    org_id: &str,
) -> Result<std::collections::HashMap<String, String>, tokio_postgres::Error> {
    Ok(pg::list_connections(client, org_id)
        .await?
        .into_iter()
        .map(|c| (c.id, c.provider))
        .collect())
}

/// Viewer+: a dataset's bindings (`GET /v1/orgs/{org}/datasets/{ds}/bindings`),
/// sources and destinations, oldest first.
async fn bindings_index(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "bindings require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let providers = match connection_providers(&client, &org_row.id).await {
        Ok(p) => p,
        Err(e) => return pg_err(e),
    };
    let mut last = match last_deliveries(&client, &d.id).await {
        Ok(l) => l,
        Err(e) => return pg_err(e),
    };
    match er_entities::dataset_binding::read::list_for_dataset(&client, &d.id).await {
        Ok(rows) => Json::<Vec<BindingItem>>(
            rows.iter()
                .map(|r| {
                    let provider = providers.get(&r.connection_id).map_or("", String::as_str);
                    BindingItem::from_row(r, &d.name, provider, last.remove(&r.id))
                })
                .collect(),
        )
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// One binding of this dataset, or the 404 an absent, removed or other
/// dataset's binding gets.
async fn binding_or_404(
    client: &tokio_postgres::Client,
    d: &pg::DatasetDetail,
    binding_id: &str,
) -> Result<er_entities::dataset_binding::DatasetBinding, Box<axum::response::Response>> {
    match er_entities::dataset_binding::read::by_id(client, &d.id, binding_id).await {
        Ok(rows) => rows.into_iter().next().ok_or_else(|| {
            Box::new(detail_err(
                StatusCode::NOT_FOUND,
                format!("no binding '{binding_id}' on dataset '{}'", d.name),
            ))
        }),
        Err(e) => Err(Box::new(pg_err(e))),
    }
}

/// Viewer+: one binding (`GET /v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}`).
async fn binding_detail(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, binding_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "bindings require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let row = match binding_or_404(&client, &d, &binding_id).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let provider = match pg::get_connection(&client, &org_row.id, &row.connection_id).await {
        Ok(c) => c.map(|c| c.provider).unwrap_or_default(),
        Err(e) => return pg_err(e),
    };
    let last = match last_deliveries(&client, &d.id).await {
        Ok(mut l) => l.remove(&row.id),
        Err(e) => return pg_err(e),
    };
    Json::<BindingItem>(BindingItem::from_row(&row, &d.name, &provider, last)).into_response()
}

/// Admin+: change a binding's read spec, cadence or delivery settings
/// (`PATCH /v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}`), validated
/// whole. A cadence change retargets the schedule the binding owns: moving to
/// a cron creates it, moving off one removes it.
async fn patch_binding(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, binding_id)): Path<(String, String, String)>,
    Json(body): Json<BindingPatchIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "bindings require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let row = match binding_or_404(&client, &d, &binding_id).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let connection = match pg::get_connection(&client, &org_row.id, &row.connection_id).await {
        Ok(Some(c)) => c,
        Ok(None) => {
            return detail_err(
                StatusCode::CONFLICT,
                "the binding's connection has been retired; remove the binding",
            );
        }
        Err(e) => return pg_err(e),
    };
    let config = match dataset_active_config(&client, &d).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let current_kinds: Option<Vec<String>> = row
        .result_kinds
        .as_ref()
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|k| k.as_str().map(str::to_string))
                .collect()
        });
    let is_source = row.direction == "ingress";
    // The merged view: what the patch names, else what is stored. Fields of
    // the other direction pass through as `None` so they are refused only
    // when the PATCH itself names them.
    let fields = BindingFields {
        source: row.source.as_deref(),
        read: body.read.as_ref().or(row.read_spec.as_ref()),
        cadence: body.cadence.as_deref().or(row.cadence.as_deref()),
        result_kinds: body.result_kinds.as_deref().or(current_kinds.as_deref()),
        format: body.format.as_deref().or(row.format.as_deref()),
        trigger: body.trigger.as_deref().or(row.delivery_trigger.as_deref()),
        path_template: body
            .path_template
            .as_deref()
            .or(row.path_template.as_deref()),
    };
    let fields = if is_source {
        BindingFields {
            result_kinds: body.result_kinds.as_deref(),
            format: body.format.as_deref(),
            trigger: body.trigger.as_deref(),
            path_template: body.path_template.as_deref(),
            ..fields
        }
    } else {
        BindingFields {
            read: body.read.as_ref(),
            cadence: body.cadence.as_deref(),
            ..fields
        }
    };
    let valid = match validate_binding(&binding_id, &row.direction, &connection, &config, &fields) {
        Ok(v) => v,
        Err(msg) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, msg),
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(e) => return pg_err(e),
    };
    // Reconcile the owned schedule with the new cadence or trigger.
    let schedule_id = match (&row.schedule_id, &valid.schedule) {
        (Some(id), Some(owned)) => {
            if let Err(e) = er_entities::schedule::update::set_binding(
                &tx,
                &owned.cron,
                &owned.params,
                &d.id,
                id,
            )
            .await
            {
                return pg_err(e);
            }
            Some(id.clone())
        }
        (None, Some(owned)) => {
            let id = er_ids::new_v7();
            if let Err(e) = er_entities::schedule::create::for_binding(
                &tx,
                &id,
                &org_row.id,
                &d.id,
                owned.kind,
                &owned.params,
                &owned.cron,
            )
            .await
            {
                return pg_err(e);
            }
            Some(id)
        }
        (Some(id), None) => {
            // Off a cron: the binding stops owning a schedule. Cleared on the
            // binding first, because the binding references it.
            if let Err(e) = er_entities::dataset_binding::update::patch(
                &tx,
                valid.read_spec.as_ref(),
                valid.cadence.as_deref(),
                None,
                valid.result_kinds.as_ref(),
                valid.format.as_deref(),
                valid.trigger.as_deref(),
                valid.path_template.as_deref(),
                &d.id,
                &binding_id,
            )
            .await
            {
                return pg_err(e);
            }
            if let Err(e) = er_entities::schedule::delete::delete(&tx, &d.id, id).await {
                return pg_err(e);
            }
            None
        }
        (None, None) => None,
    };
    if let Err(e) = er_entities::dataset_binding::update::patch(
        &tx,
        valid.read_spec.as_ref(),
        valid.cadence.as_deref(),
        schedule_id.as_deref(),
        valid.result_kinds.as_ref(),
        valid.format.as_deref(),
        valid.trigger.as_deref(),
        valid.path_template.as_deref(),
        &d.id,
        &binding_id,
    )
    .await
    {
        return pg_err(e);
    }
    if let Err(e) = tx.commit().await {
        return pg_err(e);
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        Some(&d.name),
        "binding.update",
        &json!({ "binding_id": binding_id, "schedule_id": schedule_id }),
    )
    .await;
    let last = match last_deliveries(&client, &d.id).await {
        Ok(mut l) => l.remove(&binding_id),
        Err(e) => return pg_err(e),
    };
    match binding_or_404(&client, &d, &binding_id).await {
        Ok(r) => Json::<BindingItem>(BindingItem::from_row(
            &r,
            &d.name,
            &connection.provider,
            last,
        ))
        .into_response(),
        Err(r) => *r,
    }
}

/// Admin+: remove a binding
/// (`DELETE /v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}`), and the
/// schedule it owned, in one transaction. Soft for the binding — a delivery's
/// provenance names it — and idempotent: a second call reports
/// `deleted: false`.
async fn delete_binding(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, binding_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "bindings require Postgres");
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let row = match er_entities::dataset_binding::read::by_id(&client, &d.id, &binding_id).await {
        Ok(rows) => rows.into_iter().next(),
        Err(e) => return pg_err(e),
    };
    let Some(row) = row else {
        return Json(Deleted { deleted: false }).into_response();
    };
    let _ = pg::set_actor(&client, &principal.actor).await;
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(e) => return pg_err(e),
    };
    if let Some(schedule_id) = &row.schedule_id {
        // Detach first (the binding references the schedule), then remove the
        // schedule, so the cadence stops with the binding.
        if let Err(e) = er_entities::dataset_binding::update::patch(
            &tx,
            row.read_spec.as_ref(),
            row.cadence.as_deref(),
            None,
            row.result_kinds.as_ref(),
            row.format.as_deref(),
            row.delivery_trigger.as_deref(),
            row.path_template.as_deref(),
            &d.id,
            &binding_id,
        )
        .await
        {
            return pg_err(e);
        }
        if let Err(e) = er_entities::schedule::delete::delete(&tx, &d.id, schedule_id).await {
            return pg_err(e);
        }
    }
    let deleted =
        match er_entities::dataset_binding::update::deactivate(&tx, &d.id, &binding_id).await {
            Ok(n) => n == 1,
            Err(e) => return pg_err(e),
        };
    if let Err(e) = tx.commit().await {
        return pg_err(e);
    }
    if deleted {
        let _ = pg::audit(
            &client,
            &principal.actor,
            Some(&org),
            Some(&d.name),
            "binding.delete",
            &json!({ "binding_id": binding_id, "schedule_id": row.schedule_id }),
        )
        .await;
    }
    Json(Deleted { deleted }).into_response()
}

/// The query parameters of `binding_deliveries`.
#[derive(Debug, Clone, Default, Deserialize)]
struct DeliveriesQuery {
    /// Maximum items to return; an integer, clamped to the endpoint's range when out of it.
    limit: Option<String>,
}

/// One row of a destination's delivery journal (#1607): one result kind of one
/// run, at most once per destination.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct DeliveryItem {
    /// The journal row's id. The object it wrote carries it in its metadata
    /// (`x-amz-meta-er-delivery-id`), and so does its manifest.
    id: String,
    binding_id: String,
    connection_id: String,
    /// The run delivered (its job id).
    run_id: String,
    /// `golden`, `duplicates`, `lineage` or `entity_events`.
    kind: String,
    /// `csv`, `jsonl` or `parquet`.
    format: String,
    /// The lake snapshot every delivered row is as of.
    snapshot: i64,
    /// The dataset's published config version when the delivery was queued.
    config_version: Option<i64>,
    /// What first queued it: `after_run`, `schedule` or `manual`.
    trigger: String,
    /// `queued`, `sent` (terminal: the object and its manifest are in place)
    /// or `failed` (retry with `POST …/deliveries`).
    state: String,
    /// Settled attempts, sent or failed.
    attempts: i64,
    /// The `deliver` job that last tried it.
    job_id: Option<String>,
    /// The key under the connection's bucket.
    key: Option<String>,
    /// `s3://<bucket>/<key>`.
    location: Option<String>,
    /// `s3://<bucket>/<key>.manifest.json`, once sent: the run, snapshot,
    /// config version, row count and SHA-256 of the object.
    manifest: Option<String>,
    rows: Option<i64>,
    bytes: Option<i64>,
    /// Hex SHA-256 of the object, once sent.
    sha256: Option<String>,
    /// Why the last attempt failed: `access` (the destination refused this
    /// system — the connection's health says so too), `transient`,
    /// `conflict` (another delivery's object holds the key; it is never
    /// overwritten), `precondition` or `internal`.
    error_class: Option<String>,
    error_detail: Option<String>,
    #[schema(value_type = Option<String>)]
    sent_at: Option<chrono::DateTime<chrono::Utc>>,
    #[schema(value_type = String)]
    created_at: chrono::DateTime<chrono::Utc>,
    #[schema(value_type = String)]
    updated_at: chrono::DateTime<chrono::Utc>,
}

/// `POST …/bindings/{binding_id}/deliveries`: which run to deliver.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliverIn {
    /// The run to deliver; the dataset's latest succeeded run when omitted.
    #[serde(default)]
    run_id: Option<String>,
}

/// A delivery accepted.
#[derive(Serialize, utoipa::ToSchema)]
struct DeliveryQueued {
    /// The `deliver` job; `GET …/jobs/{job_id}` follows it.
    job_id: String,
    /// The run it delivers.
    run_id: String,
    state: String,
}

/// The destination binding `binding_id` of `d`, or the response that refuses
/// it: absent or removed (404), or a source (422).
async fn destination_or_refusal(
    client: &tokio_postgres::Client,
    d: &pg::DatasetDetail,
    binding_id: &str,
) -> Result<er_entities::dataset_binding::DatasetBinding, Box<axum::response::Response>> {
    let row = binding_or_404(client, d, binding_id).await?;
    if row.direction != "egress" {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("binding '{binding_id}' is a source; deliveries go to a destination"),
        )));
    }
    Ok(row)
}

/// Viewer+: a destination's delivery journal, newest first
/// (`GET /v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}/deliveries`).
/// One row per result kind per run: where it went, its manifest, rows and
/// checksum once sent, and why it failed when it did.
async fn binding_deliveries(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, binding_id)): Path<(String, String, String)>,
    Query(params): Query<DeliveriesQuery>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "deliveries require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let binding = match destination_or_refusal(&client, &d, &binding_id).await {
        Ok(b) => b,
        Err(r) => return *r,
    };
    // The bucket names each location; a connection retired since leaves the
    // key, which is still where the object is.
    let bucket = match pg::get_connection(&client, &org_row.id, &binding.connection_id).await {
        Ok(c) => c
            .and_then(|c| connections::s3_settings_stored(&c.settings).ok())
            .map(|s| s.bucket),
        Err(e) => return pg_err(e),
    };
    let limit = read::parse_limit(params.limit.as_deref());
    let rows = match er_entities::result_delivery::read::list_for_binding(
        &client,
        &d.id,
        &binding.id,
        limit,
    )
    .await
    {
        Ok(rows) => rows,
        Err(e) => return pg_err(e),
    };
    let uri = |key: &Option<String>| {
        key.as_ref()
            .zip(bucket.as_ref())
            .map(|(k, b)| format!("s3://{b}/{k}"))
    };
    Json::<Vec<DeliveryItem>>(
        rows.into_iter()
            .map(|r| DeliveryItem {
                location: uri(&r.object_key),
                manifest: uri(&r.manifest_key),
                id: r.id,
                binding_id: r.dataset_binding_id,
                connection_id: r.connection_id,
                run_id: r.run_id,
                kind: r.kind,
                format: r.format,
                snapshot: r.snapshot,
                config_version: r.config_version,
                trigger: r.delivery_trigger,
                state: r.state,
                attempts: r.attempts,
                job_id: r.job_id,
                key: r.object_key,
                rows: r.rows,
                bytes: r.bytes,
                sha256: r.sha256,
                error_class: r.error_class,
                error_detail: r.error_detail,
                sent_at: r.sent_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            })
            .collect(),
    )
    .into_response()
}

/// Steward+: deliver a run to a destination now, or retry what failed
/// (`POST /v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}/deliveries`).
/// Body `{}` for the dataset's latest succeeded run, or `{"run_id": …}`. Only
/// the kinds not yet `sent` are written: a kind already delivered is never
/// delivered twice. Returns 202 and the `deliver` job.
async fn create_delivery(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, binding_id)): Path<(String, String, String)>,
    Json(body): Json<DeliverIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "deliveries require Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "deliver results") {
        return *r;
    }
    let binding = match destination_or_refusal(&client, &d, &binding_id).await {
        Ok(b) => b,
        Err(r) => return *r,
    };
    // The run is pinned now, so "deliver the latest" means the latest as of
    // this request, not whatever has finished by the time the job runs.
    let run =
        match er_entities::job::read::latest_succeeded_run(&client, &d.id, body.run_id.as_deref())
            .await
        {
            Ok(rows) => rows.into_iter().next(),
            Err(e) => return pg_err(e),
        };
    let Some(run) = run else {
        return match &body.run_id {
            Some(run_id) => detail_err(
                StatusCode::NOT_FOUND,
                format!("no succeeded run '{run_id}' on dataset '{}'", d.name),
            ),
            None => detail_err(
                StatusCode::CONFLICT,
                format!(
                    "no run has succeeded on dataset '{}' yet; there is nothing to deliver",
                    d.name
                ),
            ),
        };
    };
    let params = result_delivery::DeliverParams {
        binding_id: binding.id.clone(),
        run_id: Some(run.id.clone()),
        trigger: result_delivery::Trigger::Manual,
    };
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        result_delivery::KIND,
        0,
        None,
        Some(&params.to_value()),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => {
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                Some(&d.name),
                "delivery.create",
                &json!({ "binding_id": binding.id, "run_id": run.id, "job_id": job.id }),
            )
            .await;
            (
                StatusCode::ACCEPTED,
                Json(DeliveryQueued {
                    job_id: job.id,
                    run_id: run.id,
                    state: job.state,
                }),
            )
                .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Steward+: pull an sObject from Salesforce into this dataset
/// (`POST /v1/orgs/{org}/datasets/{ds}/extract`). Body: `connection_id`,
/// `object`, `source`, optional `mode` (`incremental` default | `full`),
/// `where`, `exclude_converted_leads`. Returns 202 and the job id.
///
/// Validated HERE through the same parser the executor uses, so a bad request
/// is a 422 naming the problem rather than a job that sits in the queue and
/// then fails — the `dataset_profile_run` rule. The connection is also
/// resolved now: a dangling id is the caller's typo, not the dispatcher's
/// discovery.
async fn dataset_extract_run(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let request = match crate::extract_params::ExtractRequest::from_params(&body) {
        Ok(r) => r,
        Err(message) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "extraction requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(e) = refuse_unless_active_dataset(&org_row, &d, "extraction") {
        return *e;
    }
    match pg::salesforce_connection_credential(&client, &org_row.id, &request.connection_id).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("no connection {:?} in this org", request.connection_id),
            );
        }
        Err(e) => return pg_err(e),
    }
    // The source must be a published config source, the same precondition a
    // delivery has: an extract that lands as an undeclared source would be
    // refused at ingest anyway, an hour later and off the caller's screen.
    match dataset_active_config(&client, &d).await {
        Ok(config) if !config.sources.contains_key(&request.source) => {
            let known: Vec<&str> = config.sources.keys().map(String::as_str).collect();
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "source {:?} is not declared in the published config (declared: {})",
                    request.source,
                    known.join(", ")
                ),
            );
        }
        Ok(_) => {}
        Err(r) => return *r,
    }
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "extract",
        0,
        None,
        Some(&body),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(json!({ "job": { "id": job.id, "kind": job.kind, "state": job.state } })),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Stage a steward action (the writer-lock-held path of `steward.py`
/// `try_apply_or_stage`): the dispatcher drains it when the org goes quiet. The
/// immediate-apply path needs the per-tenant writer lock on the postgres-backed
/// ducklake catalog (infra-bound), so this always stages. Returns the staged
/// `action_id` or a ready error response (404 no org, 409 not active).
async fn steward_stage(
    client: &tokio_postgres::Client,
    actor: &str,
    org: &str,
    ds: &str,
    action: &Value,
) -> Result<String, Box<axum::response::Response>> {
    let detail = match pg::get_org(client, org).await {
        Ok(Some(o)) => o,
        Ok(None) => {
            return Err(Box::new(detail_err(
                StatusCode::NOT_FOUND,
                format!("no org '{org}'"),
            )));
        }
        Err(e) => return Err(Box::new(pg_err(e))),
    };
    if detail.state != "active" {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            format!(
                "org '{org}' is {}; steward actions are accepted only when active",
                detail.state
            ),
        )));
    }
    let d = dataset_or_404(client, &detail, ds).await?;
    stage_steward_action(client, actor, (&detail.id, org, &d.id), action, false)
        .await
        .map_err(|error| Box::new(pg_err(error)))
}

async fn stage_steward_action(
    client: &impl tokio_postgres::GenericClient,
    actor: &str,
    (org_id, org, dataset_id): (&str, &str, &str),
    action: &Value,
    require_audit: bool,
) -> Result<String, tokio_postgres::Error> {
    let action_type = action
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let action_id = pg::stage_action(client, org_id, Some(dataset_id), action, actor).await?;
    let audit = pg::audit(
        client,
        actor,
        Some(org),
        None,
        &format!("steward.{action_type}"),
        &json!({ "action_id": action_id, "status": "staged" }),
    )
    .await;
    if require_audit {
        audit?;
    }
    Ok(action_id)
}

/// The staged-action response envelope (`_steward_action`): always `staged`
/// here, so `pending_until_next_reconcile` is false (immediate apply is the
/// infra-bound writer-lock path).
/// The staged response for a call that staged SEVERAL actions (O6).
///
/// A sibling of [`staged_response`] rather than a widening of it: three other
/// handlers stage exactly one action, and their response shape is read by the
/// frontend and pinned by tests. `action_id` is carried for the callers that
/// predate the list — it is the first of `action_ids`, which is the whole
/// truth.
/// Per-record steward actions, staged and waiting for an apply.
#[derive(Serialize, utoipa::ToSchema)]
struct StagedRecords {
    /// Always `staged`.
    status: &'static str,
    /// The first of `action_ids`: the single-record callers' handle.
    action_id: Option<String>,
    action_ids: Vec<String>,
    /// How many records the call named.
    count: usize,
    /// Always false: the actions land on the next apply.
    pending_until_next_reconcile: bool,
}

/// Per-record steward actions handed to ONE `apply_corrections` job.
#[derive(Serialize, utoipa::ToSchema)]
struct StagedRecordsApplied {
    /// Always `staged`: the job, not this request, applies them.
    status: &'static str,
    action_id: Option<String>,
    action_ids: Vec<String>,
    count: usize,
    pending_until_next_reconcile: bool,
    apply_job: String,
}

/// A record unmatch staged as never-rules against its entity.
#[derive(Serialize, utoipa::ToSchema)]
struct UnmatchStaged {
    /// Always `staged`.
    status: &'static str,
    entity_id: String,
    pairs: usize,
    action_ids: Vec<String>,
    /// Always true.
    pending_until_next_reconcile: bool,
}

/// A record unmatch staged and handed to an `apply_corrections` job.
#[derive(Serialize, utoipa::ToSchema)]
struct UnmatchApplied {
    /// Always `applied`.
    status: &'static str,
    entity_id: String,
    pairs: usize,
    action_ids: Vec<String>,
    apply_job: String,
}

fn staged_batch_response(status: StatusCode, action_ids: &[String]) -> axum::response::Response {
    (
        status,
        Json(StagedRecords {
            status: "staged",
            action_id: action_ids.first().cloned(),
            action_ids: action_ids.to_vec(),
            count: action_ids.len(),
            pending_until_next_reconcile: false,
        }),
    )
        .into_response()
}

/// One staged steward correction: recorded, not yet applied to the lake.
#[derive(Serialize, utoipa::ToSchema)]
struct Staged {
    /// Always `staged`.
    status: &'static str,
    action_id: String,
    /// Always false: the correction lands on the next apply, not the next run.
    pending_until_next_reconcile: bool,
}

/// One staged correction handed to an `apply_corrections` job (`apply_now`).
#[derive(Serialize, utoipa::ToSchema)]
struct StagedApplied {
    /// Always `staged`: the job, not this request, applies it.
    status: &'static str,
    action_id: String,
    /// Always false.
    pending_until_next_reconcile: bool,
    apply_job: String,
}

/// Several staged corrections, waiting for an apply.
#[derive(Serialize, utoipa::ToSchema)]
struct StagedBatch {
    /// Always `staged`.
    status: &'static str,
    action_ids: Vec<String>,
}

/// Several staged corrections handed to an `apply_corrections` job
/// (`apply_now`). Still `staged`: the job, not this request, applies them.
#[derive(Serialize, utoipa::ToSchema)]
struct StagedBatchApplied {
    /// Always `staged`.
    status: &'static str,
    action_ids: Vec<String>,
    apply_job: String,
}

/// An unmerge staged as never-rules, waiting for the next reconcile.
#[derive(Serialize, utoipa::ToSchema)]
struct UnmergeStaged {
    /// Always `staged`.
    status: &'static str,
    /// How many never-rules were staged (one per peeled record).
    pairs: usize,
    action_ids: Vec<String>,
    /// Always true.
    pending_until_next_reconcile: bool,
}

/// An unmerge staged and handed to an `apply_corrections` job.
#[derive(Serialize, utoipa::ToSchema)]
struct UnmergeApplied {
    /// Always `applied`.
    status: &'static str,
    pairs: usize,
    action_ids: Vec<String>,
    apply_job: String,
}

fn staged_response(status: StatusCode, action_id: &str) -> axum::response::Response {
    (
        status,
        Json(Staged {
            status: "staged",
            action_id: action_id.to_string(),
            pending_until_next_reconcile: false,
        }),
    )
        .into_response()
}

#[derive(Deserialize)]
struct AssertionIn {
    kind: String,
    a: String,
    b: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    apply_now: bool,
}

/// Steward+: stage an always/never assertion on a pair
/// (`POST /v1/orgs/{org}/datasets/{ds}/assertions`). With `apply_now`, also enqueue an
/// incremental rebuild that drains + applies it.
async fn add_assertion(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<AssertionIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if body.kind != "always" && body.kind != "never" {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "kind must be always | never",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let action = json!({
        "type": "add_assertion",
        "kind": body.kind,
        "a": body.a,
        "b": body.b,
        "created_by": principal.actor,
        "note": body.note,
    });
    let action_id = match steward_stage(&client, &principal.actor, &org, &ds, &action).await {
        Ok(id) => id,
        Err(r) => return *r,
    };
    if !body.apply_now {
        return staged_response(StatusCode::CREATED, &action_id);
    }
    // apply_now: enqueue the steward drain — apply the staged actions into the
    // lake, then correct (reconcile/golden/reviews over the existing scores).
    let idem = format!("assert-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(e) = refuse_unless_active(&org_row, "assertions") {
        return *e;
    }
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::CREATED,
            Json(StagedApplied {
                status: "staged",
                action_id,
                pending_until_next_reconcile: false,
                apply_job: job.id,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
struct SuppressIn {
    /// One record. Kept alongside `record_keys` because every existing caller
    /// sends this shape and a steward scripting against the API should not have
    /// to change to stay working.
    #[serde(default)]
    record_key: Option<String>,
    /// Several records in ONE call (O6). The point is not convenience: each
    /// call with `apply_now` enqueues an `apply_corrections` job, and that job
    /// runs a correction pass over the whole corpus — so suppressing 500
    /// records a call at a time queues 500 full passes. The frontend's entity
    /// view loops exactly like that today.
    #[serde(default)]
    record_keys: Vec<String>,
    #[serde(default)]
    apply_now: bool,
}

/// How many records one overlay call may carry.
///
/// The same ceiling the mass-update path uses, and surfaced the same way: over
/// it is a 422 naming the cap, never a silent truncation. A caller that thinks
/// it suppressed 3,000 records and actually suppressed 2,000 has no way to find
/// out which 1,000 are still live.
const MAX_OVERLAY_KEYS: usize = 2000;

impl SuppressIn {
    /// The requested keys, de-duplicated, in the order given.
    ///
    /// Order-preserving rather than sorted so the staged actions read back in
    /// the order the steward chose, and de-duplicated because staging the same
    /// overlay twice is two audit rows describing one decision.
    fn keys(&self) -> Vec<String> {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        self.record_keys
            .iter()
            .chain(self.record_key.iter())
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .filter(|k| seen.insert(k))
            .map(ToString::to_string)
            .collect()
    }
}

enum RecordCorrectionOrigin<'a> {
    Api,
    Browser(Option<&'a web_mutation_audit::ImpersonatedMutation>),
}

/// Steward+: stage a record overlay (`overlay` = `"suppress"` or `"protect"`), or
/// retract one. `retract=false` stages `{overlay}_record`; `retract=true` stages
/// `retract_record_overlay` (carrying `kind`). A `suppress` overlay drops the
/// record from reconcile clustering; a `protect` overlay forces it master on the
/// read path. Unlike a source tombstone, an overlay survives re-ingest (every run
/// re-reads it). With `apply_now` it enqueues the steward drain + correct.
async fn record_overlay_action(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    body: SuppressIn,
    (overlay, retract): (&'static str, bool),
    origin: RecordCorrectionOrigin<'_>,
) -> axum::response::Response {
    record_batch_actions(
        principal,
        state,
        (org, ds),
        body.keys(),
        body.apply_now,
        origin,
        move |record_key, actor| {
            if retract {
                json!({
                    "type": "retract_record_overlay",
                    "record_key": record_key,
                    "kind": overlay,
                    "created_by": actor,
                })
            } else {
                json!({
                    "type": format!("{overlay}_record"),
                    "record_key": record_key,
                    "created_by": actor,
                })
            }
        },
    )
    .await
}

/// Stage one steward action per record (each independently auditable and
/// independently retractable — the drain applies them one at a time) and,
/// with `apply_now`, enqueue ONE `apply_corrections` job for the whole batch.
/// The batch is the point: a correction pass reconciles the whole corpus, so
/// N calls with `apply_now` queue N full passes to express one decision.
async fn record_batch_actions(
    principal: Principal,
    state: AppState,
    (org, ds): (String, String),
    keys: Vec<String>,
    apply_now: bool,
    origin: RecordCorrectionOrigin<'_>,
    build: impl Fn(&str, &str) -> Value,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if keys.is_empty() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "record_key or a non-empty record_keys is required",
        );
    }
    if keys.len() > MAX_OVERLAY_KEYS {
        // Named, never truncated. A caller that thinks it suppressed 3,000
        // records and actually suppressed 2,000 has no way to find out which
        // 1,000 are still live.
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "{} records requested; at most {MAX_OVERLAY_KEYS} per call — split the batch",
                keys.len()
            ),
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(row) => row,
        Err(response) => return *response,
    };
    let dataset = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(response) => return *response,
    };
    if let Err(response) = refuse_unless_active_dataset(&org_row, &dataset, "steward actions") {
        return *response;
    }
    if let RecordCorrectionOrigin::Browser(audit) = origin {
        return match apply_browser_record_batch(
            &mut client,
            &principal,
            (&org_row.id, &org, &dataset.id),
            &keys,
            build,
            audit,
        )
        .await
        {
            Ok(receipt) => {
                (StatusCode::CREATED, Json::<StagedRecordsApplied>(receipt)).into_response()
            }
            Err(error) => pg_err(error),
        };
    }
    let mut action_ids: Vec<String> = Vec::with_capacity(keys.len());
    for record_key in &keys {
        let action = build(record_key, &principal.actor);
        match steward_stage(&client, &principal.actor, &org, &ds, &action).await {
            Ok(id) => action_ids.push(id),
            Err(r) => {
                // Partway through, the actions already staged are REAL and will
                // drain. Reporting only "failed" would leave a caller retracting
                // nothing and re-staging everything.
                if action_ids.is_empty() {
                    return *r;
                }
                return detail_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!(
                        "staged {} of {} records before failing; the staged ones will still apply",
                        action_ids.len(),
                        keys.len()
                    ),
                );
            }
        }
    }
    if !apply_now {
        return staged_batch_response(StatusCode::CREATED, &action_ids);
    }
    let idem = format!("records-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(e) = refuse_unless_active_dataset(&org_row, &d, "steward actions") {
        return *e;
    }
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(&d.id),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        // ONE apply job for the whole batch, however many records it carried.
        // That is the point of taking a list: `apply_corrections` runs a
        // correction pass over the entire corpus, so N calls mean N full passes
        // to express one decision.
        Ok(job) => (
            StatusCode::CREATED,
            Json(StagedRecordsApplied {
                status: "staged",
                action_id: action_ids.first().cloned(),
                count: keys.len(),
                action_ids,
                pending_until_next_reconcile: false,
                apply_job: job.id,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

async fn apply_browser_record_batch(
    client: &mut tokio_postgres::Client,
    principal: &Principal,
    dataset: (&str, &str, &str),
    keys: &[String],
    build: impl Fn(&str, &str) -> Value,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> Result<StagedRecordsApplied, tokio_postgres::Error> {
    let tx = client.transaction().await?;
    let mut action_ids = Vec::with_capacity(keys.len());
    for record_key in keys {
        let action = build(record_key, &principal.actor);
        action_ids.push(stage_steward_action(&tx, &principal.actor, dataset, &action, true).await?);
    }
    let (org_id, _, dataset_id) = dataset;
    let key = format!("records-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    let job = pg::enqueue(
        &tx,
        org_id,
        Some(dataset_id),
        "apply_corrections",
        0,
        Some(&key),
        Some(&params),
        principal.provenance(),
    )
    .await?;
    if let Some(audit) = audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if audit.is_some() {
        web_mutation_audit::ImpersonatedMutation::log_success();
    }
    Ok(StagedRecordsApplied {
        status: "staged",
        action_id: action_ids.first().cloned(),
        count: keys.len(),
        action_ids,
        pending_until_next_reconcile: false,
        apply_job: job.id,
    })
}

/// Steward+: exclude a record from golden assembly
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/suppress`).
async fn suppress_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SuppressIn>,
) -> impl IntoResponse {
    record_overlay_action(
        principal,
        state,
        org,
        ds,
        body,
        ("suppress", false),
        RecordCorrectionOrigin::Api,
    )
    .await
}

/// Steward+: retract a record suppression
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/unsuppress`).
async fn unsuppress_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SuppressIn>,
) -> impl IntoResponse {
    record_overlay_action(
        principal,
        state,
        org,
        ds,
        body,
        ("suppress", true),
        RecordCorrectionOrigin::Api,
    )
    .await
}

/// Steward+: pin a record master for its entity
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/protect`).
async fn protect_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SuppressIn>,
) -> impl IntoResponse {
    record_overlay_action(
        principal,
        state,
        org,
        ds,
        body,
        ("protect", false),
        RecordCorrectionOrigin::Api,
    )
    .await
}

/// Steward+: retract a record protection
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/unprotect`).
async fn unprotect_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SuppressIn>,
) -> impl IntoResponse {
    record_overlay_action(
        principal,
        state,
        org,
        ds,
        body,
        ("protect", true),
        RecordCorrectionOrigin::Api,
    )
    .await
}

async fn active_steward_dataset(
    state: &AppState,
    org: &str,
    ds: &str,
) -> Result<pg::DatasetDetail, Box<axum::response::Response>> {
    let dsn = state.dsn.as_ref().ok_or_else(|| {
        Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        ))
    })?;
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    let dataset = dataset_or_404(&client, &org_row, ds).await?;
    refuse_unless_active_dataset(&org_row, &dataset, "steward actions")?;
    Ok(dataset)
}

/// Read protect pins without opening a lake on the async executor.
async fn protected_record_keys(
    state: &AppState,
    org: &str,
    ds: &str,
) -> Result<BTreeSet<String>, Box<axum::response::Response>> {
    let dataset = active_steward_dataset(state, org, ds).await?;
    with_dataset_lake(dataset, |session, _| {
        let snapshot = read::latest_snapshot(session)?;
        read::active_overlay_keys(session, snapshot, "protect")
            .map(|keys| keys.into_iter().collect())
    })
    .await?
    .map_err(|error| {
        tracing::error!(%error, "protect pins read failed");
        Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "could not read protected records",
        ))
    })
}

/// Steward+: delete a record (spec 2.9)
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/delete`). Stronger than
/// suppress: the record leaves its entity at the next correction pass, no
/// singleton identity is kept, its membership row is pruned, and the
/// cell-data read lane stops serving it. Retractable (`records/undelete`);
/// the raw landing history is never touched.
///
/// An active protect wins: the request is a 409 naming the protected
/// records (unprotect first). The precheck reads the CURRENT lake, so a
/// protect staged but not yet applied is not visible to it — the apply path
/// gives protect precedence too, which covers that race.
async fn delete_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SuppressIn>,
) -> impl IntoResponse {
    delete_record_action(principal, state, org, ds, body, RecordCorrectionOrigin::Api).await
}

async fn delete_record_action(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    body: SuppressIn,
    origin: RecordCorrectionOrigin<'_>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let keys = body.keys();
    if keys.is_empty() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "record_key or a non-empty record_keys is required",
        );
    }
    let protected = match protected_record_keys(&state, &org, &ds).await {
        Ok(keys) => keys,
        Err(response) => return *response,
    };
    let blocked: Vec<&str> = keys
        .iter()
        .map(String::as_str)
        .filter(|k| protected.contains(*k))
        .collect();
    if !blocked.is_empty() {
        let named: Vec<&str> = blocked.iter().take(5).copied().collect();
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "{} record(s) are protected and cannot be deleted — unprotect first: {}{}",
                blocked.len(),
                named.join(", "),
                if blocked.len() > named.len() {
                    ", …"
                } else {
                    ""
                },
            ),
        );
    }
    record_overlay_action(principal, state, org, ds, body, ("delete", false), origin).await
}

/// Steward+: retract a record deletion
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/undelete`).
async fn undelete_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SuppressIn>,
) -> impl IntoResponse {
    record_overlay_action(
        principal,
        state,
        org,
        ds,
        body,
        ("delete", true),
        RecordCorrectionOrigin::Api,
    )
    .await
}

#[derive(Deserialize)]
struct VerifyIn {
    #[serde(default)]
    record_key: Option<String>,
    #[serde(default)]
    record_keys: Vec<String>,
    #[serde(default)]
    apply_now: bool,
    /// The cell to flag; absent verifies the whole row (spec 2.9).
    #[serde(default)]
    attribute: Option<String>,
}

/// Steward+: verify records or one cell of them (spec 2.9)
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/verify`). Persisted as
/// latest-wins flags per (record_key, attribute); an absent `attribute`
/// verifies the row. Verification is read-side metadata — it never changes
/// clustering — and surfaces on the member-values lane, the entity view and
/// the groups `verified` filter (1.28).
async fn verify_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<VerifyIn>,
) -> impl IntoResponse {
    record_verify_action(
        principal,
        state,
        org,
        ds,
        body,
        false,
        RecordCorrectionOrigin::Api,
    )
    .await
}

/// Steward+: retract a verification
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/unverify`).
async fn unverify_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<VerifyIn>,
) -> impl IntoResponse {
    record_verify_action(
        principal,
        state,
        org,
        ds,
        body,
        true,
        RecordCorrectionOrigin::Api,
    )
    .await
}

async fn record_verify_action(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    body: VerifyIn,
    retract: bool,
    origin: RecordCorrectionOrigin<'_>,
) -> axum::response::Response {
    if body.attribute.as_ref().is_some_and(|a| a.trim().is_empty()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "attribute must not be empty",
        );
    }
    let attribute = body.attribute;
    let records = SuppressIn {
        record_key: body.record_key,
        record_keys: body.record_keys,
        apply_now: body.apply_now,
    };
    record_batch_actions(
        principal,
        state,
        (org, ds),
        records.keys(),
        records.apply_now,
        origin,
        move |record_key, actor| {
            let mut action = json!({
                "type": if retract { "unverify_record" } else { "verify_record" },
                "record_key": record_key,
                "created_by": actor,
            });
            if let Some(attr) = &attribute {
                action["attribute"] = json!(attr);
            }
            action
        },
    )
    .await
}

/// Steward+: stage an assertion retraction
/// (`DELETE /v1/orgs/{org}/datasets/{ds}/assertions/{assertion_id}`).
async fn retract_assertion(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, assertion_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let action = json!({ "type": "retract_assertion", "assertion_id": assertion_id });
    match steward_stage(&client, &principal.actor, &org, &ds, &action).await {
        Ok(id) => staged_response(StatusCode::OK, &id),
        Err(r) => *r,
    }
}

/// The canonical (lexically ordered) form of a record pair, matching the lake's
/// assertion storage and `er_cli::canon`.
fn canon_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

/// Lift `read::active_assertions` rows `(id, a, b, kind)` into er-reconcile
/// `Assertion`s (all active; rows with an unknown kind are dropped).
fn active_to_assertions(
    rows: Vec<(String, String, String, String)>,
) -> Vec<er_reconcile::assertions::Assertion> {
    rows.into_iter()
        .filter_map(|(id, a, b, kind)| {
            let kind = match kind.as_str() {
                "always" => er_reconcile::assertions::AssertionKind::Always,
                "never" => er_reconcile::assertions::AssertionKind::Never,
                _ => return None,
            };
            Some(er_reconcile::assertions::Assertion {
                assertion_id: id,
                rec_a_key: a,
                rec_b_key: b,
                kind,
                active: true,
            })
        })
        .collect()
}

/// One CONTRADICTION-1 finding: a `never` pair forced together by `always`
/// rules, so the next reconcile cannot honour both.
#[derive(Debug, PartialEq, Serialize, utoipa::ToSchema)]
struct ContradictionItem {
    rec_a_key: String,
    rec_b_key: String,
    never_assertion_id: String,
    /// The `always` rules whose closure joins the pair.
    always_assertion_ids: Vec<String>,
    /// Every record in that `always` closure, ascending.
    component: Vec<String>,
}

impl From<er_reconcile::assertions::Contradiction> for ContradictionItem {
    fn from(c: er_reconcile::assertions::Contradiction) -> Self {
        Self {
            rec_a_key: c.rec_a_key,
            rec_b_key: c.rec_b_key,
            never_assertion_id: c.never_assertion_id,
            always_assertion_ids: c.always_assertion_ids,
            component: c.component.into_iter().collect(),
        }
    }
}

/// `GET …/assertions/contradictions`: every active contradiction.
#[derive(Serialize, utoipa::ToSchema)]
struct ContradictionList {
    contradictions: Vec<ContradictionItem>,
}

/// Viewer+: the unsatisfiable rule sets (`GET /v1/orgs/{org}/datasets/{ds}/assertions:contradictions`,
/// normalized to `/assertions/contradictions`): every active `never` whose
/// endpoints fall inside one `always`-connected component (S4.4.1
/// `check_contradiction_1`). Returns `{ contradictions: [...] }` — empty when the
/// ledger is satisfiable or absent.
async fn assertions_contradictions(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let dataset = match dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    with_dataset_lake(dataset, move |session, _dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        let active = match read::active_assertions(session, snapshot) {
            Ok(a) => a,
            Err(e) => return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake: {e}")),
        };
        let findings =
            er_reconcile::assertions::check_contradiction_1(&active_to_assertions(active));
        Json(ContradictionList {
            contradictions: findings.into_iter().map(ContradictionItem::from).collect(),
        })
        .into_response()
    })
    .await
    .unwrap_or_else(|response| *response)
}

#[derive(Deserialize)]
struct UnmergeIn {
    records: Vec<String>,
    #[serde(default = "default_true")]
    apply_now: bool,
}

fn default_true() -> bool {
    true
}

/// Steward+: split members out of a resolved entity
/// (`POST /v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}/unmerge`). `records` is the
/// member record_keys to peel off; the endpoint stages one `never` rule between
/// each and a representative member it keeps (the lexically smallest member not
/// being peeled), so the next reconcile severs them. With `apply_now` (the
/// default) it also enqueues that incremental rebuild.
///
/// It reads the entity's membership + active assertions from the org's lake to
/// pick the representative and to run the S4.4.1 contradiction precheck: if a
/// proposed `never` falls inside an existing `always`-closure the split is
/// impossible, so it refuses (409) rather than stage a self-cancelling rule.
///
/// Note: the BFF addresses this as `{entity_id}:unmerge` (the Python action
/// convention); like the other `:action` routes this server exposes the sub-path
/// form, pending the deploy-time repoint.
async fn unmerge_entity(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    Json(body): Json<UnmergeIn>,
) -> impl IntoResponse {
    unmerge_entity_action(principal, state, (org, ds), entity_id, body, None).await
}

async fn unmerge_entity_action(
    principal: Principal,
    state: AppState,
    (org, ds): (String, String),
    entity_id: String,
    body: UnmergeIn,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if let Err(response) = validate_unmerge_records(&body.records) {
        return *response;
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let plan = match plan_unmerge(&state, &org, &ds, &entity_id, body.records).await {
        Ok(plan) => plan,
        Err(response) => return *response,
    };
    apply_unmerge(
        dsn,
        &principal,
        (&org, &ds),
        &entity_id,
        plan,
        body.apply_now,
        audit,
    )
    .await
}

#[derive(Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
struct UnmergePreview {
    records: Vec<String>,
    representative: String,
    remaining: usize,
    /// Binds confirmation to the reviewed lake snapshot and member selection.
    version: Option<String>,
}

struct UnmergePlan {
    preview: UnmergePreview,
    pairs: Vec<(String, String)>,
}

fn validate_unmerge_records(records: &[String]) -> Result<(), Box<axum::response::Response>> {
    if records.is_empty() || records.len() > 100 {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "records[] must carry 1..=100 member record_keys",
        )));
    }
    Ok(())
}

async fn plan_unmerge(
    state: &AppState,
    org: &str,
    ds: &str,
    entity_id: &str,
    records: Vec<String>,
) -> Result<UnmergePlan, Box<axum::response::Response>> {
    let dataset = dataset_for_lake(state, org, ds).await?;
    plan_unmerge_on_dataset(dataset, entity_id.to_owned(), records, Vec::new()).await
}

async fn plan_unmerge_on_dataset(
    dataset: pg::DatasetDetail,
    entity_id: String,
    records: Vec<String>,
    pending: Vec<er_reconcile::assertions::Assertion>,
) -> Result<UnmergePlan, Box<axum::response::Response>> {
    // Read the entity and its assertion ledger at the same lake snapshot.
    with_dataset_lake(dataset, move |session, dataset| {
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(e) => {
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake: {e}"),
                )));
            }
        };
        let members = match read::entity_member_keys(session, snapshot, &entity_id) {
            Ok(m) => m,
            Err(e) => {
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake: {e}"),
                )));
            }
        };
        if members.is_empty() {
            return Err(Box::new(detail_err(
                StatusCode::NOT_FOUND,
                format!("no entity '{entity_id}'"),
            )));
        }
        let member_set: BTreeSet<&str> = members.iter().map(String::as_str).collect();
        // The requested records that are actually members, de-duplicated + ordered.
        let marked: BTreeSet<String> = records
            .iter()
            .filter(|r| member_set.contains(r.as_str()))
            .cloned()
            .collect();
        if marked.is_empty() {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "none of records[] are members of this entity",
            )));
        }
        if marked.len() >= members.len() {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "cannot unmerge every member; keep at least one record in the entity",
            )));
        }
        // Representative = the smallest member being kept (members is ascending).
        let representative = members
            .iter()
            .find(|m| !marked.contains(m.as_str()))
            .expect("a kept member exists (marked is a strict subset)");
        // One canonical never-pair per peeled record, against the representative.
        let proposed: Vec<(String, String)> = marked
            .iter()
            .map(|m| canon_pair(m, representative))
            .collect();

        // Contradiction-1 precheck over the active ledger + the proposed nevers.
        let active = match read::active_assertions(session, snapshot) {
            Ok(a) => a,
            Err(e) => {
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake: {e}"),
                )));
            }
        };
        let mut assertions = active_to_assertions(active);
        assertions.extend(pending);
        for (i, (a, b)) in proposed.iter().enumerate() {
            assertions.push(er_reconcile::assertions::Assertion {
                assertion_id: format!("proposed-{i}"),
                rec_a_key: a.clone(),
                rec_b_key: b.clone(),
                kind: er_reconcile::assertions::AssertionKind::Never,
                active: true,
            });
        }
        let blocking: Vec<_> = er_reconcile::assertions::check_contradiction_1(&assertions)
            .into_iter()
            .filter(|c| c.never_assertion_id.starts_with("proposed-"))
            .collect();
        if let Some(c) = blocking.first() {
            return Err(Box::new(detail_err(
                StatusCode::CONFLICT,
                format!(
                    "unmerge conflicts with an always-rule: '{}' and '{}' are forced together",
                    c.rec_a_key, c.rec_b_key
                ),
            )));
        }

        let remaining = members.len() - marked.len();
        let records: Vec<_> = marked.into_iter().collect();
        let version = pg::hash_secret(
            &json!([
                dataset.id,
                entity_id,
                snapshot,
                records,
                representative,
                remaining
            ])
            .to_string(),
        );
        Ok(UnmergePlan {
            preview: UnmergePreview {
                remaining,
                representative: representative.clone(),
                records,
                version: Some(version),
            },
            pairs: proposed,
        })
    })
    .await?
}

async fn apply_unmerge(
    dsn: &str,
    principal: &Principal,
    (org, ds): (&str, &str),
    entity_id: &str,
    plan: UnmergePlan,
    apply_now: bool,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> axum::response::Response {
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    if org_row.state != "active" {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "org '{org}' is {}; steward actions are accepted only when active",
                org_row.state
            ),
        );
    }
    let d = match dataset_or_404(&client, &org_row, ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    // The worker sees the whole plan, its audit rows and the receipt job at once.
    let tx = match client.transaction().await {
        Ok(tx) => tx,
        Err(e) => return pg_err(e),
    };
    let action_ids = match stage_separation(
        &tx,
        principal,
        (&org_row.id, org, &d.id),
        &format!("unmerge:{entity_id}"),
        &plan.pairs,
    )
    .await
    {
        Ok(ids) => ids,
        Err(error) => return pg_err(error),
    };
    let pairs = action_ids.len();
    if let Some(audit) = audit
        && let Err(error) = audit.record(&tx).await
    {
        return pg_err(error);
    }
    if !apply_now {
        if let Err(e) = tx.commit().await {
            return pg_err(e);
        }
        if audit.is_some() {
            web_mutation_audit::ImpersonatedMutation::log_success();
        }
        return (
            StatusCode::OK,
            Json(UnmergeStaged {
                status: "staged",
                pairs,
                action_ids,
                pending_until_next_reconcile: true,
            }),
        )
            .into_response();
    }
    let idem = format!("unmerge-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    let job = match pg::enqueue(
        &tx,
        &org_row.id,
        Some(d.id.as_str()),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => job,
        Err(e) => return pg_err(e),
    };
    if let Err(e) = tx.commit().await {
        return pg_err(e);
    }
    if audit.is_some() {
        web_mutation_audit::ImpersonatedMutation::log_success();
    }
    (
        StatusCode::OK,
        Json(UnmergeApplied {
            status: "applied",
            pairs,
            action_ids,
            apply_job: job.id,
        }),
    )
        .into_response()
}

async fn stage_separation(
    client: &impl tokio_postgres::GenericClient,
    principal: &Principal,
    dataset: (&str, &str, &str),
    note: &str,
    pairs: &[(String, String)],
) -> Result<Vec<String>, tokio_postgres::Error> {
    let mut action_ids = Vec::with_capacity(pairs.len());
    for (a, b) in pairs {
        let action = json!({
            "type": "add_assertion",
            "kind": "never",
            "a": a,
            "b": b,
            "created_by": principal.actor,
            "note": note,
        });
        action_ids
            .push(stage_steward_action(client, &principal.actor, dataset, &action, true).await?);
    }
    Ok(action_ids)
}

#[derive(Deserialize)]
struct UnmatchRecordIn {
    record_key: String,
    #[serde(default = "default_true")]
    apply_now: bool,
}

/// Steward+: unmatch a record from its current group
/// (`POST /v1/orgs/{org}/datasets/{ds}/records/unmatch`). Spec 2.9's Unmatch,
/// which is NOT unmerge: unmerge severs members from an entity with one
/// `never` against a kept representative; unmatch stages a `never` assertion
/// against EVERY current co-member, so the record can never re-attach to any
/// of them — "excluded from future grouping". The split lands at the next
/// reconcile (the never-cut fixpoint severs the membership); the assertions
/// persist, so every later analysis respects them.
///
/// The same S4.4.1 contradiction precheck as unmerge runs: a proposed `never`
/// inside an existing `always`-closure is a 409, not a staged rule that
/// escalates at reconcile. A protected record cannot be unmatched (the
/// fixpoint may not sever a protected membership) — 409, unprotect first.
async fn unmatch_record_route(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<UnmatchRecordIn>,
) -> impl IntoResponse {
    unmatch_record_action(
        principal,
        state,
        (org, ds),
        body,
        RecordCorrectionOrigin::Api,
    )
    .await
}

async fn unmatch_record_action(
    principal: Principal,
    state: AppState,
    (org, ds): (String, String),
    body: UnmatchRecordIn,
    origin: RecordCorrectionOrigin<'_>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let record_key = body.record_key.trim();
    if record_key.is_empty() {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "record_key is required");
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };

    // Read the record's current entity + the active assertion ledger from the
    // lake (read-only) to build the never-star and run the prechecks.
    let dataset = match active_steward_dataset(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    let dataset_id = dataset.id.clone();
    let org_id = dataset.org_id.clone();
    let read_record_key = record_key.to_owned();
    let (entity_id, proposed) = match with_dataset_lake(dataset, move |session, _| {
        let record_key = read_record_key.as_str();
        let snapshot = match read::latest_snapshot(session) {
            Ok(s) => s,
            Err(error) => {
                tracing::error!(%error, "unmatch lake read failed");
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "could not read record matching state",
                )));
            }
        };
        let entity_id = match read::entity_of_record_key(session, snapshot, record_key) {
            Ok(Some(e)) => e,
            // A pair-level never between ungrouped records is POST /assertions.
            Ok(None) => {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "record is not a member of any group; nothing to unmatch",
                )));
            }
            Err(error) => {
                tracing::error!(%error, "unmatch lake read failed");
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "could not read record matching state",
                )));
            }
        };
        let members = match read::entity_member_keys(session, snapshot, &entity_id) {
            Ok(m) => m,
            Err(error) => {
                tracing::error!(%error, "unmatch lake read failed");
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "could not read record matching state",
                )));
            }
        };
        let others: Vec<&String> = members.iter().filter(|m| m != &record_key).collect();
        if others.is_empty() {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "record is alone in its group; nothing to unmatch",
            )));
        }
        match read::active_overlay_keys(session, snapshot, "protect") {
            Ok(protected) if protected.iter().any(|k| k == record_key) => {
                return Err(Box::new(detail_err(
                    StatusCode::CONFLICT,
                    "record is protected; unprotect it before unmatching",
                )));
            }
            Ok(_) => {}
            Err(error) => {
                tracing::error!(%error, "unmatch lake read failed");
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "could not read record matching state",
                )));
            }
        }
        // One canonical never-pair per co-member.
        let proposed: Vec<(String, String)> =
            others.iter().map(|m| canon_pair(record_key, m)).collect();
        let active = match read::active_assertions(session, snapshot) {
            Ok(a) => a,
            Err(error) => {
                tracing::error!(%error, "unmatch lake read failed");
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "could not read record matching state",
                )));
            }
        };
        let mut assertions = active_to_assertions(active);
        for (i, (a, b)) in proposed.iter().enumerate() {
            assertions.push(er_reconcile::assertions::Assertion {
                assertion_id: format!("proposed-{i}"),
                rec_a_key: a.clone(),
                rec_b_key: b.clone(),
                kind: er_reconcile::assertions::AssertionKind::Never,
                active: true,
            });
        }
        let blocking: Vec<_> = er_reconcile::assertions::check_contradiction_1(&assertions)
            .into_iter()
            .filter(|c| c.never_assertion_id.starts_with("proposed-"))
            .collect();
        if let Some(c) = blocking.first() {
            return Err(Box::new(detail_err(
                StatusCode::CONFLICT,
                format!(
                    "unmatch conflicts with an always-rule: '{}' and '{}' are forced together",
                    c.rec_a_key, c.rec_b_key
                ),
            )));
        }

        Ok((entity_id, proposed))
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(response)) | Err(response) => return *response,
    };

    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    if let RecordCorrectionOrigin::Browser(audit) = origin {
        let result = async {
            let tx = client.transaction().await?;
            let action_ids = stage_separation(
                &tx,
                &principal,
                (&org_id, &org, &dataset_id),
                &format!("unmatch:{entity_id}"),
                &proposed,
            )
            .await?;
            let key = format!("unmatch-apply:{}", er_ids::new_v7());
            let params = json!({ "skip_ingest": true });
            let job = pg::enqueue(
                &tx,
                &org_id,
                Some(&dataset_id),
                "apply_corrections",
                0,
                Some(&key),
                Some(&params),
                principal.provenance(),
            )
            .await?;
            if let Some(audit) = audit {
                audit.record(&tx).await?;
            }
            tx.commit().await?;
            if audit.is_some() {
                web_mutation_audit::ImpersonatedMutation::log_success();
            }
            Ok::<_, tokio_postgres::Error>(UnmatchApplied {
                status: "applied",
                entity_id,
                pairs: action_ids.len(),
                action_ids,
                apply_job: job.id,
            })
        }
        .await;
        return match result {
            Ok(receipt) => (StatusCode::OK, Json::<UnmatchApplied>(receipt)).into_response(),
            Err(error) => pg_err(error),
        };
    }
    let mut action_ids: Vec<String> = Vec::with_capacity(proposed.len());
    for (a, b) in &proposed {
        let action = json!({
            "type": "add_assertion",
            "kind": "never",
            "a": a,
            "b": b,
            "created_by": principal.actor,
            "note": format!("unmatch:{entity_id}"),
        });
        match steward_stage(&client, &principal.actor, &org, &ds, &action).await {
            Ok(id) => action_ids.push(id),
            Err(r) => return *r,
        }
    }
    let pairs = action_ids.len();
    if !body.apply_now {
        return (
            StatusCode::OK,
            Json(UnmatchStaged {
                status: "staged",
                entity_id,
                pairs,
                action_ids,
                pending_until_next_reconcile: true,
            }),
        )
            .into_response();
    }
    let idem = format!("unmatch-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::OK,
            Json(UnmatchApplied {
                status: "applied",
                entity_id,
                pairs,
                action_ids,
                apply_job: job.id,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Viewer+: how many steward actions await the next reconcile
/// (`GET /v1/orgs/{org}/datasets/{ds}/staged`).
async fn staged_count(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // Scope-correct before anything is served: an unknown dataset 404s.
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    match pg::pending_count(&client, &d.id).await {
        Ok(n) => Json(StagedCount { pending_count: n }).into_response(),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
struct ReviewResolveIn {
    resolution: String,
}

/// Steward+: stage a review resolution
/// (`POST /v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/resolve`; the Python
/// `{review_id}:resolve` action). `resolution` is match | no_match | dismiss.
async fn resolve_review(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, review_id)): Path<(String, String, String)>,
    Json(body): Json<ReviewResolveIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if !matches!(body.resolution.as_str(), "match" | "no_match" | "dismiss") {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "resolution must be match | no_match | dismiss",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let action = json!({
        "type": "resolve_review",
        "review_id": review_id,
        "resolution": body.resolution,
    });
    match steward_stage(&client, &principal.actor, &org, &ds, &action).await {
        Ok(id) => staged_response(StatusCode::OK, &id),
        Err(r) => *r,
    }
}

/// `POST …/reviews/{review_id}/recommend`: the model's answer about one pair,
/// never applied.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct ReviewRecommendationOut {
    review_id: String,
    rec_a_key: String,
    rec_b_key: String,
    /// The matcher's probability the model was shown.
    match_probability: Option<f64>,
    /// `match`, `no_match` or `skip`; null when the model abstained.
    verdict: Option<String>,
    /// 0–1, the model's own confidence; null when it abstained.
    confidence: Option<f64>,
    /// Why, in the model's words; null when it abstained.
    reasoning: Option<String>,
    /// Null, or why there is no verdict: `refused`, `truncated` or `unusable`.
    /// An abstention is never a verdict.
    abstention: Option<String>,
    /// The model asked.
    model: String,
}

/// Steward+: ask the model about one review pair
/// (`POST /v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/recommend`, #1618).
///
/// The two records' mapped attributes and the matcher's probability go to the
/// model; the answer — `match`, `no_match` or `skip`, a confidence and a reason
/// — comes back and is **never applied**: resolving the pair is still
/// `POST …/reviews/bulk-resolve`, by a person or the dataset's `review.ai`
/// policy. Metered as `review_adjudicate`, one row per request.
///
/// Returns 409 when the organization has switched AI off and 503 when its
/// model credentials are unavailable. An unknown review returns 404, a review
/// without a record pair returns 422 and a model connection failure returns 502.
async fn recommend_review(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, review_id)): Path<(String, String, String)>,
    headers: axum::http::HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "recommendations require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "recommendations") {
        return *r;
    }
    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    if !settings.enabled {
        return detail_err(
            StatusCode::CONFLICT,
            "AI is switched off for this organization; an admin turns it on in the org's AI \
             settings",
        );
    }
    let Some(deployment) = request_deployment(&state, &client, &org, &settings, &headers).await
    else {
        return detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            if settings.own_key {
                "this organization uses its own model key, which could not be read".to_string()
            } else {
                state.ai_unavailable()
            },
        );
    };
    let account = d.entity_type == "account";
    let wanted = review_id.clone();
    let read = with_dataset_lake(d.clone(), move |session, _dataset| {
        let snapshot = match read::page_start(session, None) {
            Ok((snap, _)) => snap,
            Err(read::PageStartError::BadCursor) => {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid cursor",
                )));
            }
            Err(read::PageStartError::Lake(e)) => {
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake: {e}"),
                )));
            }
        };
        let review = match read::review_get(session, snapshot, &wanted) {
            Ok(Some(review)) => review,
            Ok(None) => {
                return Err(Box::new(detail_err(
                    StatusCode::NOT_FOUND,
                    format!("no review '{wanted}'"),
                )));
            }
            Err(e) => {
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake read: {e}"),
                )));
            }
        };
        let (Some(rec_a), Some(rec_b)) = (review.rec_a_key, review.rec_b_key) else {
            return Err(Box::new(detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("review '{wanted}' names an entity, not a record pair"),
            )));
        };
        let keys = vec![rec_a.clone(), rec_b.clone()];
        let records = match read::records_by_key(session, snapshot, &keys, account) {
            Ok(items) => items,
            Err(e) => {
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake read: {e}"),
                )));
            }
        };
        let attributes_of = |key: &str| {
            records
                .iter()
                .find(|item| item.get("record_key").and_then(Value::as_str) == Some(key))
                .and_then(|item| item.get("attributes"))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        };
        Ok((
            rec_a.clone(),
            rec_b.clone(),
            review.match_probability,
            attributes_of(&rec_a),
            attributes_of(&rec_b),
        ))
    })
    .await;
    let (rec_a, rec_b, probability, a, b) = match read {
        Ok(Ok(pair)) => pair,
        Ok(Err(response)) | Err(response) => return *response,
    };
    let model = deployment.model_for(settings.model.as_deref());
    let ai = match ai_review::client(&deployment, &model) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "building the model client failed");
            return detail_err(StatusCode::BAD_GATEWAY, "the model could not be reached");
        }
    };
    let outcome = match er_ai::adjudicate::adjudicate(&ai, &a, &b, probability).await {
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!(error = %errfmt::chain(&e), "the recommendation call failed");
            return model_call_failed(&e);
        }
    };
    let (out, usage, abstained) = match outcome {
        er_ai::adjudicate::Outcome::Recommended {
            recommendation,
            model: answered_by,
            usage,
        } => (
            ReviewRecommendationOut {
                review_id: review_id.clone(),
                rec_a_key: rec_a,
                rec_b_key: rec_b,
                match_probability: probability,
                verdict: Some(recommendation.verdict.as_str().to_string()),
                confidence: Some(recommendation.confidence),
                reasoning: Some(recommendation.reasoning),
                abstention: None,
                model: answered_by,
            },
            usage,
            false,
        ),
        er_ai::adjudicate::Outcome::Abstained { why, usage } => (
            ReviewRecommendationOut {
                review_id: review_id.clone(),
                rec_a_key: rec_a,
                rec_b_key: rec_b,
                match_probability: probability,
                verdict: None,
                confidence: None,
                reasoning: None,
                abstention: Some(
                    match why {
                        er_ai::adjudicate::Abstention::Refused { .. } => "refused",
                        er_ai::adjudicate::Abstention::Truncated => "truncated",
                        er_ai::adjudicate::Abstention::Unusable => "unusable",
                    }
                    .to_string(),
                ),
                model: model.clone(),
            },
            usage,
            true,
        ),
    };
    if let Err(e) = er_entities::ai_usage_record::create::record(
        &client,
        &er_ids::new_v7(),
        &org_row.id,
        &d.id,
        &source_analysis::request_id(),
        ai_review::PURPOSE,
        &out.model,
        1,
        i64::from(abstained),
        i64::try_from(usage.input_tokens).unwrap_or(i64::MAX),
        i64::try_from(usage.output_tokens).unwrap_or(i64::MAX),
    )
    .await
    {
        tracing::warn!(error = %e, "metering a recommendation failed");
    }
    (StatusCode::OK, Json(out)).into_response()
}

/// Admin+: judge the dataset's grey band now
/// (`POST /v1/orgs/{org}/datasets/{ds}/ai-review`), rather than after the next
/// run (#1613). Queues one `ai_review` job; the dataset's published
/// `review.ai` policy decides what it does, the org's AI switch decides
/// whether it runs at all, and `max_decisions_per_run` caps it like any run's.
/// Refused up front with the reason when the switch, the org's key or the
/// policy means the job would do nothing.
async fn start_ai_review(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "AI review requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "AI reviews") {
        return *r;
    }
    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    if !settings.enabled {
        return detail_err(
            StatusCode::CONFLICT,
            "AI is switched off for this org; turn it on in the org's AI settings first",
        );
    }
    if settings.own_key {
        return detail_err(
            StatusCode::CONFLICT,
            "this org uses its own model key, and unattended AI review runs only on the \
             deployment's key for now",
        );
    }
    let policy = match d.active_config_version {
        Some(version) => match pg::get_config_version(&client, &d.id, version).await {
            Ok(Some(v)) => load_config_str(&v.yaml).map(|c| c.review.ai).ok(),
            Ok(None) => None,
            Err(e) => return pg_err(e),
        },
        None => None,
    };
    if !policy.is_some_and(|p| p.is_active()) {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "dataset '{ds}' has no AI review policy: publish a config with \
                 `review.ai.mode: recommend` or `decide` first"
            ),
        );
    }
    let idem = format!("ai-review:manual:{}", er_ids::new_v7());
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        ai_review::KIND,
        0,
        Some(&idem),
        Some(&json!({ "trigger": "manual" })),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(json!({ "job": { "id": job.id, "kind": job.kind, "state": job.state } })),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// One pair a model judged without a person present (#1613), as the review
/// screen shows it.
#[derive(Serialize, utoipa::ToSchema)]
struct AiAdjudicationOut {
    id: String,
    review_id: String,
    rec_a_key: String,
    rec_b_key: String,
    /// The matcher's probability the model was shown.
    match_probability: Option<f64>,
    /// `decided` (resolved under the model's name), `left` (answered, kept for
    /// a person) or `abstained` (no verdict).
    outcome: String,
    /// `match`, `no_match` or `skip`; null when the model abstained.
    verdict: Option<String>,
    /// The model's own confidence (0–1); null when it abstained.
    confidence: Option<f64>,
    /// The model's reason, in one or two sentences.
    reasoning: Option<String>,
    /// Why there is no verdict, when there is none.
    abstention: Option<String>,
    model: String,
    /// The resolution staged, when the outcome is `decided`.
    resolution: Option<String>,
    /// The actor the resolution was staged as, `ai:<model>`.
    decided_by: Option<String>,
    /// Who undid the decision, when someone did.
    overridden_by: Option<String>,
    /// When the decision was undone (RFC 3339); null while it stands.
    overridden_at: Option<String>,
    /// The run whose finish queued the judging job; null when started by hand.
    run_id: Option<String>,
    job_id: String,
    /// When the judgement was recorded (RFC 3339).
    created_at: String,
}

impl From<er_entities::ai_adjudication::AiAdjudication> for AiAdjudicationOut {
    fn from(row: er_entities::ai_adjudication::AiAdjudication) -> Self {
        Self {
            id: row.id,
            review_id: row.review_id,
            rec_a_key: row.rec_a_key,
            rec_b_key: row.rec_b_key,
            match_probability: row.match_probability,
            outcome: row.outcome,
            verdict: row.verdict,
            confidence: row.confidence,
            reasoning: row.reasoning,
            abstention: row.abstention,
            model: row.model,
            resolution: row.resolution,
            decided_by: row.decided_by,
            overridden_by: row.overridden_by,
            overridden_at: row.overridden_at.map(|at| at.to_rfc3339()),
            run_id: row.run_id,
            job_id: row.job_id,
            created_at: row.created_at.to_rfc3339(),
        }
    }
}

/// `GET …/ai-adjudications`: one page of AI judgements, newest first.
#[derive(Serialize, utoipa::ToSchema)]
struct AiAdjudicationPage {
    items: Vec<AiAdjudicationOut>,
    /// Pass back as `cursor` for the next page; null on the last.
    next_cursor: Option<String>,
}

/// How many reviews one `review_id` lookup may name.
const AI_ADJUDICATION_IDS_MAX: usize = 200;

/// Viewer+: what the model said about this dataset's grey band
/// (`GET /v1/orgs/{org}/datasets/{ds}/ai-adjudications`), newest first (#1613).
/// `outcome` narrows to `decided`, `left` or `abstained`; `review_id` (repeat
/// it, up to 200) narrows to those reviews, which is how the queue shows the
/// model's answer beside a pair it left; `cursor` and `limit` page.
async fn ai_adjudications_list(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(query.as_deref().unwrap_or_default()).unwrap_or_default();
    let value = |name: &str| {
        pairs
            .iter()
            .find(|(k, v)| k == name && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_string())
    };
    let outcome = value("outcome");
    if outcome
        .as_deref()
        .is_some_and(|o| !matches!(o, "decided" | "left" | "abstained"))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "outcome must be decided | left | abstained",
        );
    }
    let mut ids: Vec<String> = Vec::new();
    for (k, v) in &pairs {
        if k == "review_id" && !v.is_empty() && !ids.contains(v) {
            ids.push(v.clone());
        }
    }
    if ids.len() > AI_ADJUDICATION_IDS_MAX {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("at most {AI_ADJUDICATION_IDS_MAX} review_id values per request"),
        );
    }
    let limit = read::parse_limit(value("limit").as_deref());
    let Some(dsn) = &state.dsn else {
        return detail_err(StatusCode::NOT_IMPLEMENTED, "AI review requires Postgres");
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let joined = (!ids.is_empty()).then(|| ids.join("\u{1f}"));
    let rows = match er_entities::ai_adjudication::read::page(
        &client,
        &org_row.id,
        &d.id,
        outcome.as_deref(),
        joined.as_deref(),
        value("cursor").as_deref(),
        limit + 1,
    )
    .await
    {
        Ok(rows) => rows,
        Err(e) => return pg_err(e),
    };
    let more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
    let items: Vec<AiAdjudicationOut> = rows
        .into_iter()
        .take(usize::try_from(limit).unwrap_or(usize::MAX))
        .map(AiAdjudicationOut::from)
        .collect();
    let next_cursor = if more {
        items.last().map(|i| i.id.clone())
    } else {
        None
    };
    Json(AiAdjudicationPage { items, next_cursor }).into_response()
}

/// Steward+: undo a decision a model made on a review
/// (`POST /v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/undo-ai`, #1613).
/// Stages the retraction of the assertion the decision wrote and the review's
/// return to the queue, applies both — the pair is a question again, and an
/// entity the decision merged splits unless other evidence still joins it —
/// and records who undid it, on the judgement and in the audit log. The model
/// never judges that pair again.
async fn undo_ai_decision(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, review_id)): Path<(String, String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "steward actions") {
        return *r;
    }
    let judged = match er_entities::ai_adjudication::read::by_review(
        &client,
        &org_row.id,
        &d.id,
        &review_id,
    )
    .await
    {
        Ok(rows) => rows.into_iter().next(),
        Err(e) => return pg_err(e),
    };
    let Some(judged) = judged.filter(|j| j.outcome == "decided") else {
        return detail_err(
            StatusCode::NOT_FOUND,
            format!("the model made no decision on review '{review_id}'"),
        );
    };
    if judged.overridden_at.is_some() {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "the model's decision on review '{review_id}' was already undone by {}",
                judged.overridden_by.as_deref().unwrap_or("someone")
            ),
        );
    }
    let Some(assertion_id) = judged.action_id.clone() else {
        return detail_err(
            StatusCode::CONFLICT,
            "the decision carries no staged action to retract",
        );
    };
    // Marked first: a second undo racing this one finds it taken and stops,
    // rather than both staging the same retraction.
    match er_entities::ai_adjudication::update::mark_overridden(
        &client,
        &principal.actor,
        &org_row.id,
        &d.id,
        &review_id,
    )
    .await
    {
        Ok(rows) if rows.is_empty() => {
            return detail_err(
                StatusCode::CONFLICT,
                format!("the model's decision on review '{review_id}' was already undone"),
            );
        }
        Ok(_) => {}
        Err(e) => return pg_err(e),
    }
    let mut action_ids = Vec::new();
    for action in [
        json!({ "type": "retract_assertion", "assertion_id": assertion_id }),
        json!({ "type": "reopen_review", "review_id": review_id }),
    ] {
        match pg::stage_action(&client, &org_row.id, Some(&d.id), &action, &principal.actor).await {
            Ok(id) => action_ids.push(id),
            Err(e) => return pg_err(e),
        }
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        Some(&ds),
        "ai.override",
        &json!({
            "review_id": review_id,
            "undid": judged.resolution,
            "decided_by": judged.decided_by,
            "model": judged.model,
            "confidence": judged.confidence,
            "action_ids": action_ids,
        }),
    )
    .await;
    let idem = format!("ai-undo-apply:{}", er_ids::new_v7());
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&json!({ "skip_ingest": true })),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::OK,
            Json(StagedBatchApplied {
                status: "staged",
                action_ids,
                apply_job: job.id,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

/// One column of a sample profiled outside er-server, as
/// `POST …/source-analysis` takes it: statistics and value SHAPES, never a
/// value.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SourceSampleColumnIn {
    /// The column's name, as delivered.
    name: String,
    /// 0–1: the share of rows where it is present and not blank.
    fill_rate: f64,
    /// 0–1: distinct values over populated ones, counted exactly. The only
    /// figure a record key is accepted on.
    #[serde(default)]
    distinct_ratio: Option<f64>,
    /// 0–1: the same, estimated.
    #[serde(default)]
    distinct_ratio_approx: Option<f64>,
    /// Shapes of its frequent values — letters as `a`, digits as `9`. At most
    /// four are kept, and each is re-shaped here, so a value sent as a shape
    /// still reaches the model only as its shape.
    #[serde(default)]
    shapes: Vec<String>,
    /// 0–1: the share of populated values that parse as an integer.
    #[serde(default)]
    parses_as_integer: Option<f64>,
    /// 0–1: … as a number.
    #[serde(default)]
    parses_as_number: Option<f64>,
    /// 0–1: … as a date.
    #[serde(default)]
    parses_as_date: Option<f64>,
    /// 0–1: … as a timestamp.
    #[serde(default)]
    parses_as_timestamp: Option<f64>,
    /// 0–1: … as a boolean.
    #[serde(default)]
    parses_as_boolean: Option<f64>,
    /// Mean trimmed length.
    #[serde(default)]
    length_avg: Option<f64>,
    /// Longest trimmed length.
    #[serde(default)]
    length_max: Option<i64>,
    /// 0–1: the share of values with leading or trailing whitespace.
    #[serde(default)]
    padded_share: Option<f64>,
}

/// A sample profiled outside er-server.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SourceSampleIn {
    /// Rows the sample covered.
    row_count: i64,
    /// At most 80.
    columns: Vec<SourceSampleColumnIn>,
}

/// Ordered names from the source header, with the spelling used in the file.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SourceMappingIn {
    columns: Vec<String>,
}

/// Suggested source configuration. A missing choice needs manual input.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SourceMappingProposal {
    entity_type: String,
    record_id_column: Option<String>,
    updated_at_column: Option<String>,
    /// Suggested mappings in declaration order. Ingest hashes source values in this order.
    mappings: Vec<SourceColumnMapping>,
}

/// Steward+: propose a mapping from header names for this dataset's entity type
/// (`POST /v1/orgs/{org}/datasets/{ds}/source-mapping`).
/// Returns the original column spelling. An ambiguous or unrecognized field
/// stays unmapped. Accepts headers only, makes no model call and writes no state.
/// Repeating the same request for the same dataset type returns the same proposal.
async fn propose_source_mapping(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<SourceMappingIn>,
) -> impl IntoResponse {
    if let Err(error) = guard(&principal, &org, Role::Steward) {
        return error.into_response();
    }
    let dataset = match active_steward_dataset(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return *response,
    };
    if body.columns.iter().all(|name| name.trim().is_empty()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "provide at least one named source column",
        );
    }
    let proposal = er_ai::source_analysis::header_mapping(&dataset.entity_type, &body.columns);
    Json(SourceMappingProposal {
        entity_type: dataset.entity_type,
        record_id_column: proposal.record_id.map(str::to_owned),
        updated_at_column: proposal.updated_at.map(str::to_owned),
        mappings: proposal
            .mapping
            .into_iter()
            .map(|(attribute, column)| SourceColumnMapping {
                attribute: attribute.to_owned(),
                column: column.to_owned(),
            })
            .collect(),
    })
    .into_response()
}

/// `POST …/source-analysis`'s body: exactly one of `source` or `sample`.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SourceAnalysisIn {
    /// A delivered source, analysed from its latest raw profile. Every
    /// delivery writes one, whatever the adapter.
    #[serde(default)]
    source: Option<String>,
    /// A sample profiled elsewhere: the CSV wizard profiles the file in the
    /// browser, before anything is delivered.
    #[serde(default)]
    sample: Option<SourceSampleIn>,
}

/// A column proposed for a role.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SourceAnalysisColumnOut {
    column: String,
    /// 0–1.
    confidence: f64,
    reason: String,
    /// `profile` when the statistics alone support it; `model` when the model
    /// added or confirmed it.
    basis: String,
}

/// A proposed attribute mapping.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SourceAnalysisMappingOut {
    /// A canonical attribute of the dataset's entity type.
    attribute: String,
    column: String,
    /// 0–1.
    confidence: f64,
    reason: String,
    /// `profile` or `model`.
    basis: String,
}

/// A proposed cleanup rule for one mapped attribute.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SourceAnalysisCleanupOut {
    attribute: String,
    /// A transform rule in the config's own shape (`{"op": "trim"}`,
    /// `{"op": "strip", "chars": "()-"}`), as `transforms.<attribute>` takes
    /// it.
    #[schema(value_type = Object)]
    rule: Value,
    reason: String,
}

/// A sign the source's rows are not one per golden record of the dataset's
/// grain.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SourceAnalysisGrainOut {
    /// `finer_grain` (the rows carry a finer entity — measured by the dataset
    /// grain rule P015, or by its person-column evidence), `repeating_grain`
    /// (P015's repetition alone) or `grain_mismatch` (the model's reading).
    code: String,
    message: String,
    /// The columns that show it.
    evidence: Vec<String>,
    /// 0–1.
    confidence: f64,
    /// `profile` or `model`.
    basis: String,
}

/// `POST …/source-analysis`: a proposal, never applied.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SourceAnalysisOut {
    /// The source analysed; null for a sample.
    source: Option<String>,
    /// The dataset's grain: `person` or `account`.
    entity_type: String,
    /// The raw profile read; null for a sample.
    profile_run_id: Option<String>,
    /// Rows the profile or sample measured.
    row_count: i64,
    /// `answered` when the model's reading is merged in; otherwise why not —
    /// `off` (the org switched AI off), `no_key`, `abstained` or `failed` —
    /// and the proposal is the statistics' alone.
    ai_status: String,
    /// One sentence saying why there is no model reading; null when there is.
    ai_detail: Option<String>,
    /// The model asked; null when none was.
    model: Option<String>,
    /// Record-key candidates, best first.
    record_key: Vec<SourceAnalysisColumnOut>,
    /// Change-time candidates, best first.
    updated_at: Vec<SourceAnalysisColumnOut>,
    mappings: Vec<SourceAnalysisMappingOut>,
    cleanup: Vec<SourceAnalysisCleanupOut>,
    grain: Vec<SourceAnalysisGrainOut>,
    /// The findings already on the source's raw profile (the dataset's grain
    /// checks among them); empty for a sample.
    findings: Vec<read::ProfileFinding>,
}

/// The answer to an interactive model call that produced nothing: 503 when
/// the provider refused the deployment's access to the model — a deployment
/// an operator has to fix, said as such rather than as an outage — and the
/// 502 every other failure has always been. The provider's own message,
/// which can name the calling role and the account, is in the log, never here.
fn model_call_failed(error: &er_ai::anthropic::CallError) -> axum::response::Response {
    match error {
        er_ai::anthropic::CallError::AccessRefused { .. } => detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("{error}; an operator grants it"),
        ),
        _ => detail_err(StatusCode::BAD_GATEWAY, "the model could not be reached"),
    }
}

/// The private BFF's credential header, supported until the last web writer
/// switches over. The public listener removes this header before routing.
const AI_KEY_HEADER: &str = "x-er-ai-key";

/// Resolve the key only after the handler has authorized the workspace. A
/// configured vault is authoritative, including when its row cannot be opened.
async fn request_deployment(
    state: &AppState,
    client: &tokio_postgres::Client,
    org: &str,
    settings: &pg::AiSettings,
    headers: &axum::http::HeaderMap,
) -> Option<ai_review::Deployment> {
    if !settings.enabled {
        return None;
    }
    if !settings.own_key {
        return state.anthropic.clone();
    }
    let key = if let Some(vault) = &state.web_vault {
        let rows = er_entities::erweb::org_ai_settings::read::model_key(client, org)
            .await
            .ok()?;
        let row = rows.first()?;
        vault.model_key(org, row.ciphertext.as_deref()?, row.nonce.as_deref()?)?
    } else {
        headers.get(AI_KEY_HEADER)?.to_str().ok()?.trim().to_owned()
    };
    if key.is_empty() {
        return None;
    }
    Some(ai_review::Deployment::Anthropic {
        api_key: key,
        base_url: match &state.anthropic {
            Some(ai_review::Deployment::Anthropic { base_url, .. }) => base_url.clone(),
            _ => er_ai::anthropic::DEFAULT_BASE_URL.to_string(),
        },
    })
}

/// Steward+: propose a source's record key, change time, mapping, grain fit
/// and cleanup (`POST /v1/orgs/{org}/datasets/{ds}/source-analysis`, #1614).
///
/// Body: `{"source": "<name>"}` analyses a delivered source — any adapter —
/// from its latest raw profile; `{"sample": {…}}` analyses statistics a
/// caller measured itself. **Only statistics and value shapes reach the
/// model**: a profile's frequent values are reduced to shapes here and
/// dropped, and a sample's shapes are re-shaped.
///
/// **It never applies anything**: the answer is a proposal a person accepts or
/// edits field by field. The statistics' proposal always comes back. The
/// model's reading is merged in only when the org's AI switch is on and a
/// key reaches er-server, and `ai_status` says which. An abstention returns
/// the statistics' proposal with the reason, never a guess. Every call is
/// metered (`ai_usage_records`, purpose `source_analysis`).
///
/// 409 when the source has no raw profile yet (deliver it first); 422 for a
/// body that names neither or both, or a malformed sample.
async fn analyse_source(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    Json(body): Json<SourceAnalysisIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let SourceAnalysisIn { source, sample } = body;
    if source.is_some() == sample.is_some() {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "name exactly one of `source` (a delivered source) or `sample` (statistics measured elsewhere)",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "source analysis requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "source analysis") {
        return *r;
    }
    let entity_type = d.entity_type.clone();

    let (profile, profile_run_id, findings) = if let Some(sample) = sample {
        let columns = sample
            .columns
            .into_iter()
            .map(|c| er_ai::source_analysis::ColumnStats {
                name: c.name,
                fill_rate: c.fill_rate,
                distinct_ratio: c.distinct_ratio,
                distinct_ratio_approx: c.distinct_ratio_approx,
                shapes: c.shapes,
                parses_as_integer: c.parses_as_integer,
                parses_as_number: c.parses_as_number,
                parses_as_date: c.parses_as_date,
                parses_as_timestamp: c.parses_as_timestamp,
                parses_as_boolean: c.parses_as_boolean,
                length_avg: c.length_avg,
                length_max: c.length_max,
                letter_case: None,
                padded_share: c.padded_share,
            })
            .collect();
        match source_analysis::from_sample(&entity_type, sample.row_count, columns) {
            Ok(profile) => (profile, None, Vec::new()),
            Err(message) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
        }
    } else {
        let source_name = source.clone().unwrap_or_default();
        let lake_type = entity_type.clone();
        let read = with_dataset_lake(d.clone(), move |session, _dataset| {
            let snapshot = match read::page_start(session, None) {
                Ok((snap, _)) => snap,
                Err(read::PageStartError::BadCursor) => {
                    return Err(Box::new(detail_err(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "invalid cursor",
                    )));
                }
                Err(read::PageStartError::Lake(e)) => {
                    return Err(Box::new(detail_err(
                        StatusCode::SERVICE_UNAVAILABLE,
                        format!("lake: {e}"),
                    )));
                }
            };
            match read::latest_raw_profile(session, snapshot, &source_name) {
                Ok(Some(raw)) => Ok((
                    source_analysis::from_raw_profile(&lake_type, raw.row_count, &raw.columns),
                    Some(raw.profile_run_id),
                    raw.findings,
                )),
                Ok(None) => Err(Box::new(detail_err(
                    StatusCode::CONFLICT,
                    format!(
                        "source '{source_name}' has no delivery profiled in this dataset yet: \
                         deliver it first, or send a `sample`"
                    ),
                ))),
                Err(e) => Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake read: {e}"),
                ))),
            }
        })
        .await;
        match read {
            Ok(Ok(found)) => found,
            Ok(Err(response)) | Err(response) => return *response,
        }
    };

    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    let deployment = request_deployment(&state, &client, &org, &settings, &headers).await;
    // The dataset grain rules' verdict (#1612), measured where a delivery
    // was: it stands whatever the model reads.
    let grain = source_analysis::grain_warnings(&entity_type, &profile, &findings);
    let analysed = if !settings.enabled {
        source_analysis::baseline_only(&profile, grain, source_analysis::Skipped::Off)
    } else if let Some(deployment) = deployment {
        let model = deployment.model_for(settings.model.as_deref());
        source_analysis::analyse(&deployment, &model, &profile, grain).await
    } else {
        source_analysis::baseline_only(&profile, grain, state.ai_skipped(&settings))
    };
    if let (Some(model), Some(usage)) = (&analysed.model, analysed.usage) {
        source_analysis::meter(&client, &org_row.id, &d.id, model, usage).await;
    }

    let analysis = analysed.analysis;
    let column = |c: er_ai::source_analysis::ColumnChoice| SourceAnalysisColumnOut {
        column: c.column,
        confidence: c.confidence,
        reason: c.reason,
        basis: c.basis.to_string(),
    };
    let out = SourceAnalysisOut {
        source,
        entity_type,
        profile_run_id,
        row_count: profile.row_count,
        ai_status: analysed
            .skipped
            .map_or("answered", source_analysis::Skipped::status)
            .to_string(),
        ai_detail: analysed.skipped.map(source_analysis::Skipped::detail),
        model: analysed.model,
        record_key: analysis.record_key.into_iter().map(column).collect(),
        updated_at: analysis.updated_at.into_iter().map(column).collect(),
        mappings: analysis
            .mappings
            .into_iter()
            .map(|m| SourceAnalysisMappingOut {
                attribute: m.attribute,
                column: m.column,
                confidence: m.confidence,
                reason: m.reason,
                basis: m.basis.to_string(),
            })
            .collect(),
        cleanup: analysis
            .cleanup
            .into_iter()
            .map(|c| SourceAnalysisCleanupOut {
                attribute: c.attribute,
                rule: c.rule,
                reason: c.reason,
            })
            .collect(),
        grain: analysis
            .grain
            .into_iter()
            .map(|g| SourceAnalysisGrainOut {
                code: g.code.to_string(),
                message: g.message,
                evidence: g.evidence,
                confidence: g.confidence,
                basis: g.basis.to_string(),
            })
            .collect(),
        findings,
    };
    (StatusCode::OK, Json(out)).into_response()
}

/// `POST …/config/explain`'s body.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct ConfigExplainIn {
    /// The block the rule is from: `blocking`, `comparisons`, `survivorship`,
    /// `transforms`, `constraints`, `quality` or `thresholds`.
    block: String,
    /// The rule's YAML text — only this reaches the model, never the rest of
    /// the config. 1 to 8000 characters.
    rule: String,
}

/// `POST …/config/explain`: a rule in plain language.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct ConfigExplainOut {
    block: String,
    /// Two short paragraphs at most; null when the model abstained.
    explanation: Option<String>,
    /// Null, or why there is no explanation (`refused`, `truncated`,
    /// `unusable`).
    abstention: Option<String>,
    model: String,
}

/// `POST …/config/draft`'s body.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct ConfigDraftIn {
    /// The change, in a sentence or two. 1 to 2000 characters.
    instruction: String,
}

/// `POST …/config/draft` and `POST …/config/starter`: YAML for a person to
/// review and store as a draft version, never published here.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct ConfigProposalOut {
    /// Whether there is anything to store. False when the model left the
    /// config unchanged — what it is asked to do with an ambiguous request —
    /// and `summary` then says why.
    drafted: bool,
    /// For a draft, the whole updated document; for a starter, a fragment
    /// holding `blocking`, `comparisons` and `thresholds` only. Null when not
    /// drafted.
    yaml: Option<String>,
    summary: String,
    model: String,
}

/// The org's AI switch and key for a config assistant, or the documented
/// refusal: 409 with AI off, 503 with no key reaching the server.
async fn assistant_deployment(
    state: &AppState,
    client: &tokio_postgres::Client,
    org: &str,
    settings: &pg::AiSettings,
    headers: &axum::http::HeaderMap,
) -> Result<(ai_review::Deployment, String), Box<axum::response::Response>> {
    if !settings.enabled {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            "AI is switched off for this organization; an admin turns it on in the org's AI \
             settings",
        )));
    }
    let Some(deployment) = request_deployment(state, client, org, settings, headers).await else {
        return Err(Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            if settings.own_key {
                "this organization uses its own model key, which could not be read".to_string()
            } else {
                state.ai_unavailable()
            },
        )));
    };
    let model = deployment.model_for(settings.model.as_deref());
    Ok((deployment, model))
}

/// Viewer+: explain one config rule in plain language
/// (`POST /v1/orgs/{org}/datasets/{ds}/config/explain`, #1717).
///
/// Only the rule's text reaches the model, never the rest of the config. The
/// answer says what the rule does to the data, what removing it would change,
/// and one example — and says which part it is unsure of rather than guessing.
/// Metered (`config_explain`).
///
/// 409 when AI is switched off; 503 when no model key reaches the server;
/// 422 for an unknown block or an empty rule; 502 when the model could not be
/// reached.
async fn explain_config_rule(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ConfigExplainIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let rule = body.rule.trim().to_string();
    if rule.is_empty() || rule.chars().count() > 8_000 {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the rule must be 1 to 8000 characters",
        );
    }
    let Some(request) = er_ai::config_assist::explain_request(&body.block, &rule) else {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "block must be one of {}",
                er_ai::config_assist::EXPLAINABLE_BLOCKS.join(", ")
            ),
        );
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the assistants require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    let (deployment, model) =
        match assistant_deployment(&state, &client, &org, &settings, &headers).await {
            Ok(found) => found,
            Err(response) => return *response,
        };
    match ask_config_explanation(
        &client,
        (&org_row.id, &d.id),
        body.block,
        request,
        &deployment,
        &model,
    )
    .await
    {
        Ok(explanation) => Json::<ConfigExplainOut>(explanation).into_response(),
        Err(response) => *response,
    }
}

async fn ask_config_explanation(
    client: &tokio_postgres::Client,
    (org_id, dataset_id): (&str, &str),
    block: String,
    request: er_ai::anthropic::JsonRequest,
    deployment: &ai_review::Deployment,
    model: &str,
) -> Result<ConfigExplainOut, Box<axum::response::Response>> {
    let Ok(ai) = ai_review::client_with(
        deployment,
        model,
        er_ai::config_assist::effort_for_explanation(),
    ) else {
        return Err(Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            "the model could not be reached",
        )));
    };
    let outcome = match er_ai::config_assist::ask(&ai, &request).await {
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!(error = %errfmt::chain(&e), "the explanation call failed");
            return Err(Box::new(model_call_failed(&e)));
        }
    };
    let (out, usage, abstained) = match outcome {
        er_ai::config_assist::Outcome::Answered {
            json,
            model: answered_by,
            usage,
        } => {
            let explanation = er_ai::config_assist::parse_explanation(&json);
            let abstained = explanation.is_none();
            (
                ConfigExplainOut {
                    block,
                    abstention: abstained.then(|| "unusable".to_string()),
                    explanation,
                    model: answered_by,
                },
                usage,
                abstained,
            )
        }
        er_ai::config_assist::Outcome::Abstained { why, usage } => (
            ConfigExplainOut {
                block,
                explanation: None,
                abstention: Some(why.to_string()),
                model: model.to_owned(),
            },
            usage,
            true,
        ),
    };
    source_analysis::meter_request(
        client,
        org_id,
        dataset_id,
        config_assist::PURPOSE_EXPLAIN,
        &out.model,
        (usage.input_tokens, usage.output_tokens, abstained),
    )
    .await;
    Ok(out)
}

/// The dataset's published config text, or the documented refusal.
async fn published_config_text(
    client: &tokio_postgres::Client,
    d: &pg::DatasetDetail,
    ds: &str,
) -> Result<String, Box<axum::response::Response>> {
    let Some(version) = d.active_config_version else {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            format!("dataset '{ds}' has no published configuration yet"),
        )));
    };
    match pg::get_config_version(client, &d.id, version).await {
        Ok(Some(v)) => Ok(v.yaml),
        Ok(None) => Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            format!("dataset '{ds}' has no published configuration yet"),
        ))),
        Err(e) => Err(Box::new(pg_err(e))),
    }
}

/// Admin+: draft a config change from a sentence
/// (`POST /v1/orgs/{org}/datasets/{ds}/config/draft`, #1717).
///
/// The published config and the instruction reach the model, and it returns
/// the whole updated document. That document is checked with the workspace's
/// own config loader before it comes back, so a draft that would fail at
/// publish is refused here, with the reason. **Nothing is stored or
/// published**: store the YAML as a draft version (`POST …/config/versions`)
/// and publish it once a person has read the diff. A request the model finds
/// ambiguous comes back undrafted, with its reason. Metered (`config_author`).
///
/// 409 when AI is switched off or nothing is published yet; 503 when no model
/// key reaches the server; 422 for an empty instruction; 502 when the model
/// could not be reached or its draft does not load.
async fn draft_config_change(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ConfigDraftIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let instruction = body.instruction.trim().to_string();
    if instruction.is_empty() || instruction.chars().count() > 2_000 {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "an instruction of 1 to 2000 characters is required",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the assistants require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    let (deployment, model) =
        match assistant_deployment(&state, &client, &org, &settings, &headers).await {
            Ok(found) => found,
            Err(response) => return *response,
        };
    let current = match published_config_text(&client, &d, &ds).await {
        Ok(text) => text,
        Err(response) => return *response,
    };
    match ask_config_draft(
        &client,
        (&org_row.id, &d.id),
        &current,
        &instruction,
        &deployment,
        &model,
    )
    .await
    {
        Ok(proposal) => Json::<ConfigProposalOut>(proposal).into_response(),
        Err(response) => *response,
    }
}

async fn ask_config_draft(
    client: &tokio_postgres::Client,
    (org_id, dataset_id): (&str, &str),
    current: &str,
    instruction: &str,
    deployment: &ai_review::Deployment,
    model: &str,
) -> Result<ConfigProposalOut, Box<axum::response::Response>> {
    let request = er_ai::config_assist::author_request(current, instruction);
    let Ok(ai) = ai_review::client_with(
        deployment,
        model,
        er_ai::config_assist::effort_for_authoring(),
    ) else {
        return Err(Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            "the model could not be reached",
        )));
    };
    let outcome = match er_ai::config_assist::ask(&ai, &request).await {
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!(error = %errfmt::chain(&e), "the drafting call failed");
            return Err(Box::new(model_call_failed(&e)));
        }
    };
    let (json, answered_by, usage) = match outcome {
        er_ai::config_assist::Outcome::Answered { json, model, usage } => (json, model, usage),
        er_ai::config_assist::Outcome::Abstained { why, usage } => {
            source_analysis::meter_request(
                client,
                org_id,
                dataset_id,
                config_assist::PURPOSE_AUTHOR,
                model,
                (usage.input_tokens, usage.output_tokens, true),
            )
            .await;
            return Err(Box::new(detail_err(
                StatusCode::BAD_GATEWAY,
                format!("the model did not return a usable configuration ({why})"),
            )));
        }
    };
    let parsed = er_ai::config_assist::parse_yaml_and_summary(&json);
    source_analysis::meter_request(
        client,
        org_id,
        dataset_id,
        config_assist::PURPOSE_AUTHOR,
        &answered_by,
        (usage.input_tokens, usage.output_tokens, parsed.is_none()),
    )
    .await;
    let Some((yaml, summary)) = parsed else {
        return Err(Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            "the model did not return a usable configuration: the reply carried no yaml",
        )));
    };
    match config_assist::check_draft(&yaml, current) {
        Ok(config_assist::Drafted::Changed) => Ok(ConfigProposalOut {
            drafted: true,
            yaml: Some(yaml),
            summary,
            model: answered_by,
        }),
        Ok(config_assist::Drafted::Unchanged) => Ok(ConfigProposalOut {
            drafted: false,
            yaml: None,
            summary: if summary.is_empty() {
                "the configuration was left unchanged".to_string()
            } else {
                summary
            },
            model: answered_by,
        }),
        Err(reason) => Err(Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            format!("the model did not return a usable configuration: {reason}"),
        ))),
    }
}

/// Admin+: propose a starting matching config for the dataset's mapped
/// attributes (`POST /v1/orgs/{org}/datasets/{ds}/config/starter`, #1717).
///
/// Only the attribute NAMES the sources map reach the model — no values, no
/// counts. The answer is a fragment of `blocking`, `comparisons` and
/// `thresholds` only, checked to name only mapped attributes. **Nothing is
/// stored**: merge it into a draft and publish once read. Metered
/// (`config_author`).
///
/// 409 when AI is switched off or nothing is published yet; 503 when no model
/// key reaches the server; 422 when the sources map no attributes yet; 502
/// when the model could not be reached or its fragment is not usable.
async fn propose_starter_config(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the assistants require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    let (deployment, model) =
        match assistant_deployment(&state, &client, &org, &settings, &headers).await {
            Ok(found) => found,
            Err(response) => return *response,
        };
    let current = match published_config_text(&client, &d, &ds).await {
        Ok(text) => text,
        Err(response) => return *response,
    };
    let proposal = match ask_config_starter(&client, &d, &current, &deployment, &model).await {
        Ok(proposal) => proposal,
        Err(response) => return *response,
    };
    (
        StatusCode::OK,
        Json(ConfigProposalOut {
            drafted: true,
            yaml: Some(proposal.yaml),
            summary: proposal.summary,
            model: proposal.model,
        }),
    )
        .into_response()
}

struct StarterProposal {
    yaml: String,
    summary: String,
    model: String,
}

async fn ask_config_starter(
    client: &tokio_postgres::Client,
    dataset: &pg::DatasetDetail,
    current: &str,
    deployment: &ai_review::Deployment,
    model: &str,
) -> Result<StarterProposal, Box<axum::response::Response>> {
    let attributes = match load_config_str(current) {
        Ok(config) => config_assist::mapped_attributes(&config),
        Err(_) => Vec::new(),
    };
    if attributes.is_empty() {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "this dataset's sources map no attributes yet — add a source first",
        )));
    }
    let request = er_ai::config_assist::starter_request(&dataset.entity_type, &attributes);
    let Ok(ai) = ai_review::client_with(
        deployment,
        model,
        er_ai::config_assist::effort_for_authoring(),
    ) else {
        return Err(Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            "the model could not be reached",
        )));
    };
    let outcome = match er_ai::config_assist::ask(&ai, &request).await {
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!(error = %errfmt::chain(&e), "the starter call failed");
            return Err(Box::new(model_call_failed(&e)));
        }
    };
    let (json, answered_by, usage) = match outcome {
        er_ai::config_assist::Outcome::Answered { json, model, usage } => (json, model, usage),
        er_ai::config_assist::Outcome::Abstained { why, usage } => {
            source_analysis::meter_request(
                client,
                &dataset.org_id,
                &dataset.id,
                config_assist::PURPOSE_AUTHOR,
                model,
                (usage.input_tokens, usage.output_tokens, true),
            )
            .await;
            return Err(Box::new(detail_err(
                StatusCode::BAD_GATEWAY,
                format!("the model did not return a usable starter ({why})"),
            )));
        }
    };
    let parsed = er_ai::config_assist::parse_yaml_and_summary(&json);
    source_analysis::meter_request(
        client,
        &dataset.org_id,
        &dataset.id,
        config_assist::PURPOSE_AUTHOR,
        &answered_by,
        (usage.input_tokens, usage.output_tokens, parsed.is_none()),
    )
    .await;
    let Some((yaml, summary)) = parsed else {
        return Err(Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            "the model did not return a usable starter: the reply carried no yaml",
        )));
    };
    config_assist::check_starter(&yaml, &attributes).map_err(|reason| {
        Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            format!("the model did not return a usable starter: {reason}"),
        ))
    })?;
    Ok(StarterProposal {
        yaml,
        summary,
        model: answered_by,
    })
}

/// `POST …/profile/explain`'s body: which profile to narrate.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct ProfileNarrativeIn {
    /// The corpus stage: `raw`, `standardized` or `golden`.
    subject: String,
    /// The source system; required for `raw`.
    source: Option<String>,
    /// Profile tier, 1 or 2.
    tier: i64,
}

/// `POST …/profile/explain`: a short briefing on a profiled corpus.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct ProfileNarrativeOut {
    /// At most four short paragraphs of prose; null when the model abstained.
    summary: Option<String>,
    /// Draft blocking suggestions the model offered, one per entry, for a
    /// person to review; empty when it offered none.
    blocking: Vec<String>,
    /// Null, or why there is no narrative (`refused`, `truncated`,
    /// `unusable`).
    abstention: Option<String>,
    model: String,
}

/// Viewer+: narrate a corpus stage's latest profile
/// (`POST /v1/orgs/{org}/datasets/{ds}/profile/explain`, #1718).
///
/// What reaches the model is the profile's STATISTICS — counts, rates,
/// lengths, the top value's share, findings and candidate-key costs — read
/// with values redacted and reduced to an allowlist, so no value can reach the
/// prompt. The answer explains what will hurt matching and what to do, and
/// may offer draft blocking rules. Nothing is changed. Metered
/// (`profile_narrative`).
///
/// 409 when AI is switched off or nothing has profiled the corpus yet; 503
/// when no model key reaches the server; 422 for an unknown subject or tier;
/// 502 when the model could not be reached.
async fn narrate_profile(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ProfileNarrativeIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Viewer) {
        return e.into_response();
    }
    let request = match crate::profile_params::ProfileRequest::from_params(&json!({
        "subject": body.subject,
        "source": body.source,
        "tier": body.tier,
    })) {
        Ok(r) => r,
        Err(message) => return detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
    };
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "the narrative requires Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    let (deployment, model) =
        match assistant_deployment(&state, &client, &org, &settings, &headers).await {
            Ok(found) => found,
            Err(response) => return *response,
        };
    let read = with_dataset_lake(d.clone(), move |session, _dataset| {
        let (snapshot, _) = read::page_start(session, None).map_err(|e| match e {
            read::PageStartError::BadCursor => "invalid cursor".to_string(),
            read::PageStartError::Lake(e) => e,
        })?;
        let source_system = request
            .source
            .clone()
            .unwrap_or_else(|| er_cli::profile::NO_SOURCE.to_string());
        // Values redacted whatever the caller's role: the narrative is built
        // from statistics, and a value that is never read cannot be sent.
        read::profile(
            session,
            snapshot,
            request.subject.as_str(),
            &source_system,
            request.tier,
            false,
        )
    })
    .await;
    let report = match read {
        Ok(Ok(read::Profile::Report(report))) => report,
        Ok(Ok(read::Profile::NotYet(_))) => {
            return detail_err(
                StatusCode::CONFLICT,
                "nothing has profiled this corpus yet; profile it first",
            );
        }
        Ok(Err(e)) => {
            return detail_err(StatusCode::SERVICE_UNAVAILABLE, format!("lake read: {e}"));
        }
        Err(response) => return *response,
    };
    let narratable = profile_narrative::narratable(&report);
    let Ok(ai) = ai_review::client(&deployment, &model) else {
        return detail_err(StatusCode::BAD_GATEWAY, "the model could not be reached");
    };
    let outcome = match er_ai::ask::ask(&ai, &er_ai::narrate::request(&narratable)).await {
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!(error = %errfmt::chain(&e), "the narrative call failed");
            return model_call_failed(&e);
        }
    };
    let (out, usage, abstained) = match outcome {
        er_ai::ask::Outcome::Answered {
            json,
            model: answered_by,
            usage,
        } => match er_ai::narrate::parse_narrative(&json) {
            Some(narrative) => (
                ProfileNarrativeOut {
                    summary: Some(narrative.summary),
                    blocking: narrative.blocking,
                    abstention: None,
                    model: answered_by,
                },
                usage,
                false,
            ),
            None => (
                ProfileNarrativeOut {
                    summary: None,
                    blocking: Vec::new(),
                    abstention: Some("unusable".to_string()),
                    model: answered_by,
                },
                usage,
                true,
            ),
        },
        er_ai::ask::Outcome::Abstained { why, usage } => (
            ProfileNarrativeOut {
                summary: None,
                blocking: Vec::new(),
                abstention: Some(why.to_string()),
                model: model.clone(),
            },
            usage,
            true,
        ),
    };
    source_analysis::meter_request(
        &client,
        &org_row.id,
        &d.id,
        profile_narrative::PURPOSE,
        &out.model,
        (usage.input_tokens, usage.output_tokens, abstained),
    )
    .await;
    (StatusCode::OK, Json(out)).into_response()
}

/// One enrichment suggestion.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct EnrichSuggestionOut {
    /// The golden field: one of the fields `override_field` accepts.
    field: String,
    /// The proposed value; never empty and never the current one.
    value: String,
    reason: String,
}

/// `POST …/golden-records/{entity_id}/enrich`: proposed fills and
/// normalizations for one golden record. Nothing is applied.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct EnrichOut {
    suggestions: Vec<EnrichSuggestionOut>,
    /// True when the model declined; `suggestions` is then empty.
    refused: bool,
    model: String,
}

/// Steward+: propose fills and normalizations for one golden record
/// (`POST /v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}/enrich`,
/// #1718).
///
/// The model sees exactly that record's enrichable fields — names, email,
/// phone, birth date and address parts — and nothing else, and is told to
/// treat them as data and never to invent an identifier. A suggestion for any
/// other field, an empty value or the current one is dropped. **Nothing is
/// applied**: apply an accepted one with `POST …/golden-records/{id}/override`
/// or a mass update. Metered (`enrich`).
///
/// 409 when AI is switched off; 503 when no model key reaches the server; 404
/// for an unknown entity; 502 when the model could not be reached or its
/// answer is unreadable.
async fn enrich_golden_record(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: axum::http::HeaderMap,
) -> impl IntoResponse {
    if let Err(error) = guard(&principal, &org, Role::Steward) {
        return error.into_response();
    }
    match enrich_record(&state, (&org, &ds), entity_id, &headers).await {
        Ok(result) => (StatusCode::OK, Json::<EnrichOut>(result)).into_response(),
        Err(response) => *response,
    }
}

async fn enrich_record(
    state: &AppState,
    (org, ds): (&str, &str),
    entity_id: String,
    headers: &axum::http::HeaderMap,
) -> Result<EnrichOut, Box<axum::response::Response>> {
    let dsn = state.dsn.as_deref().ok_or_else(|| {
        Box::new(detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "enrichment requires Postgres",
        ))
    })?;
    let client = connect_pg(dsn).await?;
    let org_row = org_or_404(&client, org).await?;
    let d = dataset_or_404(&client, &org_row, ds).await?;
    let settings = pg::ai_settings(&client, &org_row.id)
        .await
        .map_err(|error| Box::new(pg_err(error)))?;
    let (deployment, model) = assistant_deployment(state, &client, org, &settings, headers).await?;
    let wanted = entity_id.clone();
    let read = with_dataset_lake(d.clone(), move |session, dataset| {
        let entity_type = match dataset.entity_type.as_str() {
            "account" => er_config::EntityType::Account,
            _ => er_config::EntityType::Person,
        };
        let snapshot = read::latest_snapshot(session)?;
        let detail = read::entity_detail(session, entity_type, snapshot, &wanted)?;
        Ok::<_, String>(detail.map(|found| {
            serde_json::to_value(read::GoldenDetail::from(found))
                .ok()
                .and_then(|detail| detail.get("golden").and_then(Value::as_object).cloned())
                .unwrap_or_default()
        }))
    })
    .await;
    let golden = match read {
        Ok(Ok(Some(golden))) => golden,
        Ok(Ok(None)) => {
            return Err(Box::new(detail_err(
                StatusCode::NOT_FOUND,
                format!("no entity '{entity_id}'"),
            )));
        }
        Ok(Err(e)) => {
            return Err(Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake read: {e}"),
            )));
        }
        Err(response) => return Err(response),
    };
    let Ok(ai) = ai_review::client(&deployment, &model) else {
        return Err(Box::new(detail_err(
            StatusCode::BAD_GATEWAY,
            "the model could not be reached",
        )));
    };
    let outcome = match er_ai::ask::ask(&ai, &er_ai::enrich::request(&golden)).await {
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!(error = %errfmt::chain(&e), "the enrichment call failed");
            return Err(Box::new(model_call_failed(&e)));
        }
    };
    // Metered as soon as the call returns, refusals included: a refusal
    // consumed tokens.
    let (answer, answered_by, usage, refused) = match outcome {
        er_ai::ask::Outcome::Answered {
            json,
            model: answered_by,
            usage,
        } => (Some(json), answered_by, usage, false),
        er_ai::ask::Outcome::Abstained { usage, .. } => (None, model.clone(), usage, true),
    };
    let suggestions = answer
        .as_ref()
        .map(|json| er_ai::enrich::parse_suggestions(json, &golden));
    source_analysis::meter_request(
        &client,
        &org_row.id,
        &d.id,
        enrich_purpose(),
        &answered_by,
        (
            usage.input_tokens,
            usage.output_tokens,
            refused || matches!(suggestions, Some(None)),
        ),
    )
    .await;
    let suggestions = match suggestions {
        None => Vec::new(),
        Some(Some(found)) => found,
        Some(None) => {
            return Err(Box::new(detail_err(
                StatusCode::BAD_GATEWAY,
                "the enrichment model returned an unreadable response",
            )));
        }
    };
    Ok(EnrichOut {
        suggestions: suggestions
            .into_iter()
            .map(|s| EnrichSuggestionOut {
                field: s.field,
                value: s.value,
                reason: s.reason,
            })
            .collect(),
        refused,
        model: answered_by,
    })
}

/// The metering purpose of an enrichment.
const fn enrich_purpose() -> &'static str {
    "enrich"
}

/// `POST …/survivorship/suggest`'s body.
#[derive(Debug, Clone, Default, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SurvivorshipSuggestIn {
    /// A draft config document whose chains and source ranks are the ones to
    /// improve on — the draft open in the survivorship editor. Omitted, the
    /// dataset's active config is.
    #[serde(default)]
    yaml: Option<String>,
}

/// One golden attribute's suggested chain.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SurvivorshipRuleOut {
    /// The survivorship token (`email`, `address`, a group's token).
    attribute: String,
    /// The chain as configured, without the terminal `record_key ASC`.
    current: Vec<String>,
    /// The chain suggested, in the config's own words; the loader appends the
    /// terminal tiebreak.
    suggested: Vec<String>,
    /// 0–1.
    confidence: f64,
    reason: String,
    /// `profile` when the statistics alone support it; `model` when the model
    /// added or confirmed it.
    basis: String,
}

/// One source's place in the suggested trust order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SurvivorshipRankOut {
    source: String,
    /// The suggested `priority_rank`; 1 is most trusted.
    rank: i64,
    /// Its `priority_rank` now.
    current_rank: Option<i64>,
}

/// The suggested source trust order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SurvivorshipTrustOut {
    /// Every source, most trusted first.
    order: Vec<SurvivorshipRankOut>,
    reason: String,
    /// `profile` or `model`.
    basis: String,
}

/// One source's statistics for one attribute — what the suggestion read.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SurvivorshipStatOut {
    attribute: String,
    source: String,
    records: i64,
    /// 0–1.
    fill_rate: f64,
    /// 0–1; null for an attribute with no validity flag.
    valid_rate: Option<f64>,
    /// Entities where this source and another both carry the attribute.
    shared_entities: i64,
    /// 0–1: of those, how often this source's value equals another source's.
    agreement: Option<f64>,
}

/// One attribute's disagreement statistics.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SurvivorshipContestOut {
    attribute: String,
    /// Entities whose sources carry two or more different values.
    contested_entities: i64,
    /// 0–1: how often the most recent record carries the value most sources
    /// agree on; null when no entity has such a value.
    newest_agrees: Option<f64>,
}

/// `POST …/survivorship/suggest`: a suggestion, never applied.
#[derive(Debug, Serialize, utoipa::ToSchema)]
struct SurvivorshipSuggestOut {
    /// The lake snapshot the statistics were read at.
    snapshot: i64,
    /// `answered` when the model's reading is merged in; otherwise why not —
    /// `off`, `no_key`, `abstained` or `failed` — and the suggestion is the
    /// statistics' alone.
    ai_status: String,
    /// One sentence saying why there is no model reading; null when there is.
    ai_detail: Option<String>,
    /// The model asked; null when none was.
    model: Option<String>,
    /// Only the attributes worth changing; empty when nothing is.
    rules: Vec<SurvivorshipRuleOut>,
    /// Null when the trust order should stay as it is.
    trust: Option<SurvivorshipTrustOut>,
    contests: Vec<SurvivorshipContestOut>,
    statistics: Vec<SurvivorshipStatOut>,
}

/// Steward+: suggest survivorship rules and a source trust order from each
/// source's field quality
/// (`POST /v1/orgs/{org}/datasets/{ds}/survivorship/suggest`, #1617).
///
/// Body: an optional draft `yaml` to improve on (default: the active config).
/// The statistics — per source and golden attribute, fill, validity and
/// agreement with the other sources; per attribute, how often the newest
/// record carries the agreed value — are read from the lake at one snapshot.
/// **Only statistics reach the model**, and only when the org's AI switch is on
/// and a key reaches er-server; the statistics' suggestion always comes back,
/// and `ai_status` says which. An abstention is the statistics' suggestion
/// with the reason, never a guess. Metered (`survivorship_suggest`).
///
/// **It never applies anything.** Apply what you accept to a draft and send it
/// to `POST …/survivorship/preview` to see what it does to real golden records.
///
/// 409 when the dataset has no active config or has resolved nothing yet; 422
/// for a draft that does not load.
async fn suggest_survivorship(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    Json(body): Json<SurvivorshipSuggestIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "survivorship suggestions require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Err(r) = refuse_unless_active_dataset(&org_row, &d, "survivorship suggestions") {
        return *r;
    }
    let yaml = if let Some(yaml) = body.yaml {
        yaml
    } else {
        let Some(version) = d.active_config_version else {
            return detail_err(
                StatusCode::CONFLICT,
                format!("dataset '{ds}' has no active config to suggest survivorship for"),
            );
        };
        match pg::get_config_version(&client, &d.id, version).await {
            Ok(Some(v)) => v.yaml,
            Ok(None) => {
                return detail_err(
                    StatusCode::CONFLICT,
                    format!("dataset '{ds}' has no active config to suggest survivorship for"),
                );
            }
            Err(e) => return pg_err(e),
        }
    };
    let config = match load_config_str(&yaml) {
        Ok(c) => c,
        Err(e) => {
            return detail_err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("the config does not load: {}", errfmt::chain(&e)),
            );
        }
    };
    let account = d.entity_type == "account";
    let lake_config = config.clone();
    let read = with_dataset_lake(d.clone(), move |session, _dataset| {
        let snapshot = match read::page_start(session, None) {
            Ok((snap, _)) => snap,
            Err(read::PageStartError::BadCursor) => {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid cursor",
                )));
            }
            Err(read::PageStartError::Lake(e)) => {
                return Err(Box::new(detail_err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("lake: {e}"),
                )));
            }
        };
        match er_cli::survivorship_stats::survivorship_stats(
            session,
            snapshot,
            &lake_config,
            account,
        ) {
            Ok(Some(measured)) => Ok(measured),
            Ok(None) => Err(Box::new(detail_err(
                StatusCode::CONFLICT,
                "this dataset has resolved nothing yet: run it first, so there are golden \
                 records whose sources can be compared",
            ))),
            Err(e) => Err(Box::new(detail_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("lake read: {e:#}"),
            ))),
        }
    })
    .await;
    let measured = match read {
        Ok(Ok(measured)) => measured,
        Ok(Err(response)) | Err(response) => return *response,
    };
    let profile = survivorship_suggest::profile(&config, account, &measured);

    let settings = match pg::ai_settings(&client, &org_row.id).await {
        Ok(s) => s,
        Err(e) => return pg_err(e),
    };
    let deployment = request_deployment(&state, &client, &org, &settings, &headers).await;
    let suggested = if !settings.enabled {
        survivorship_suggest::baseline_only(&profile, source_analysis::Skipped::Off)
    } else if let Some(deployment) = deployment {
        let model = deployment.model_for(settings.model.as_deref());
        survivorship_suggest::suggest(&deployment, &model, &profile).await
    } else {
        survivorship_suggest::baseline_only(&profile, state.ai_skipped(&settings))
    };
    if let (Some(model), Some(usage)) = (&suggested.model, suggested.usage) {
        survivorship_suggest::meter(&client, &org_row.id, &d.id, model, usage).await;
    }

    let suggestion = suggested.suggestion;
    let out = SurvivorshipSuggestOut {
        snapshot: measured.snapshot,
        ai_status: suggested
            .skipped
            .map_or("answered", source_analysis::Skipped::status)
            .to_string(),
        ai_detail: suggested
            .skipped
            .map(|s| s.detail_for(survivorship_suggest::ALONE)),
        model: suggested.model,
        rules: suggestion
            .rules
            .into_iter()
            .map(|r| SurvivorshipRuleOut {
                attribute: r.attribute,
                current: r.current,
                suggested: r.suggested,
                confidence: r.confidence,
                reason: r.reason,
                basis: r.basis.to_string(),
            })
            .collect(),
        trust: suggestion.trust.map(|t| SurvivorshipTrustOut {
            order: t
                .order
                .into_iter()
                .map(|r| SurvivorshipRankOut {
                    source: r.source,
                    rank: r.rank,
                    current_rank: r.current_rank,
                })
                .collect(),
            reason: t.reason,
            basis: t.basis.to_string(),
        }),
        contests: profile
            .contests
            .iter()
            .map(|c| SurvivorshipContestOut {
                attribute: c.attribute.clone(),
                contested_entities: c.contested_entities,
                newest_agrees: c.newest_agrees,
            })
            .collect(),
        statistics: profile
            .stats
            .iter()
            .map(|s| SurvivorshipStatOut {
                attribute: s.attribute.clone(),
                source: s.source.clone(),
                records: s.records,
                fill_rate: s.fill_rate,
                valid_rate: s.valid_rate,
                shared_entities: s.shared_entities,
                agreement: s.agreement,
            })
            .collect(),
    };
    (StatusCode::OK, Json(out)).into_response()
}

#[derive(Deserialize)]
struct BulkResolveItem {
    review_id: String,
    resolution: String,
}

#[derive(Deserialize)]
struct BulkResolveIn {
    items: Vec<BulkResolveItem>,
    #[serde(default)]
    apply_now: bool,
}

/// Steward+: stage many review resolutions in one window
/// (`POST /v1/orgs/{org}/datasets/{ds}/reviews/bulk-resolve`). 1..=200 items; with `apply_now`
/// also enqueues the drain job.
async fn bulk_resolve_reviews(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<BulkResolveIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if body.items.is_empty() || body.items.len() > 200 {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "items must be 1..=200");
    }
    if !body
        .items
        .iter()
        .all(|i| matches!(i.resolution.as_str(), "match" | "no_match" | "dismiss"))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "resolution must be match | no_match | dismiss",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    // One active-org check for the whole batch.
    let org_row = match pg::get_org(&client, &org).await {
        Ok(Some(o)) if o.state == "active" => o,
        Ok(Some(o)) => {
            return detail_err(
                StatusCode::CONFLICT,
                format!(
                    "org '{org}' is {}; steward actions are accepted only when active",
                    o.state
                ),
            );
        }
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    let mut action_ids = Vec::new();
    for item in &body.items {
        let action = json!({
            "type": "resolve_review",
            "review_id": item.review_id,
            "resolution": item.resolution,
        });
        match pg::stage_action(
            &client,
            &org_row.id,
            Some(d.id.as_str()),
            &action,
            &principal.actor,
        )
        .await
        {
            Ok(id) => action_ids.push(id),
            Err(e) => return pg_err(e),
        }
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "steward.bulk_resolve",
        &json!({ "count": action_ids.len() }),
    )
    .await;
    if !body.apply_now {
        return (
            StatusCode::OK,
            Json(StagedBatch {
                status: "staged",
                action_ids,
            }),
        )
            .into_response();
    }
    let idem = format!("bulk-resolve-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::OK,
            Json(StagedBatchApplied {
                status: "staged",
                action_ids,
                apply_job: job.id,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

#[derive(Deserialize)]
struct MergeOverrideIn {
    attribute: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    clear: bool,
}

#[derive(Deserialize)]
struct MergeGroupIn {
    records: Vec<String>,
    master: String,
    #[serde(default)]
    overrides: Vec<MergeOverrideIn>,
    #[serde(default)]
    review_id: Option<String>,
    #[serde(default)]
    apply_now: bool,
}

/// Steward+: merge a GROUP of records from the review dialog
/// (`POST /v1/orgs/{org}/datasets/{ds}/merges`). One bundle, staged together so
/// one drain applies it atomically from the steward's point of view:
///
///   - an `always` assertion star to the chosen master (every non-master
///     record), which is what forces the merge at the next reconcile;
///   - `protect_record` on the master, so the read path elects it;
///   - each field override as `override_field_by_record` keyed by the MASTER's
///     record_key — the merge's entity id is minted at reconcile and cannot be
///     known here, so the pin rides the record and the assemble-time UPDATEs
///     resolve it through the fresh membership;
///   - `resolve_review(match)` when the dialog names its review.
///
/// The bundle's origin is derived, not declared: a `review_id` means the
/// detected-group dialog (`review`), its absence means an arbitrary selection
/// (`manual`, spec 2.10). The origin lands in the assertion notes and the
/// audit detail, so a manual merge is distinguishable from a scored one in
/// both stores — and there is no client-supplied flag to spoof.
///
/// Overrides carry no record_key of their own BY DESIGN: "copy this member's
/// value" pins the VALUE against the master, so it survives the source record
/// later leaving the entity. 2..=50 distinct records, 0..=11 overrides, master
/// must be one of the records.
async fn merge_group(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<MergeGroupIn>,
) -> impl IntoResponse {
    merge_group_action(
        principal,
        state,
        (org, ds),
        body,
        RecordCorrectionOrigin::Api,
    )
    .await
}

async fn merge_group_action(
    principal: Principal,
    state: AppState,
    (org, ds): (String, String),
    body: MergeGroupIn,
    origin: RecordCorrectionOrigin<'_>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    let records: Vec<&str> = body.records.iter().map(String::as_str).collect();
    let distinct: std::collections::BTreeSet<&&str> = records.iter().collect();
    if records.len() < 2
        || records.len() > MAX_MERGE_MEMBERS
        || distinct.len() != records.len()
        || records.iter().any(|r| r.is_empty())
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "records must be 2..=50 distinct, non-empty record keys",
        );
    }
    if !records.contains(&body.master.as_str()) {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "master must be one of records",
        );
    }
    let override_attrs: std::collections::BTreeSet<&str> = body
        .overrides
        .iter()
        .map(|o| o.attribute.as_str())
        .collect();
    if override_attrs.len() != body.overrides.len()
        || !override_attrs.iter().all(|a| any_overridable(a))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "each override needs a distinct attribute in the golden field set",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match pg::get_org(&client, &org).await {
        Ok(Some(o)) if o.state == "active" => o,
        Ok(Some(o)) => {
            return detail_err(
                StatusCode::CONFLICT,
                format!(
                    "org '{org}' is {}; steward actions are accepted only when active",
                    o.state
                ),
            );
        }
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Some(a) = override_attrs
        .iter()
        .find(|a| !dataset_overridable(&d.entity_type).contains(a))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "'{a}' is not an overridable golden field of a {} dataset",
                d.entity_type
            ),
        );
    }
    // A protected record may not be consumed by a merge as a NON-master
    // member (spec 2.9: a protected record survives a mass merge untouched) —
    // the always-star would force it in and the protect pin would silently
    // lose. Merging INTO a protected master is the one allowed shape.
    let protected = match protected_record_keys(&state, &org, &ds).await {
        Ok(keys) => keys,
        Err(response) => return *response,
    };
    let blocked: Vec<&str> = records
        .iter()
        .copied()
        .filter(|r| *r != body.master.as_str() && protected.contains(*r))
        .collect();
    if !blocked.is_empty() {
        return detail_err(
            StatusCode::CONFLICT,
            format!(
                "protected records cannot join a merge as non-master members — make them the master or unprotect first: {}",
                blocked.join(", ")
            ),
        );
    }
    if let RecordCorrectionOrigin::Browser(audit) = origin {
        let result = stage_browser_merge_group(
            &mut client,
            &principal,
            (&org_row.id, &org, &d.id),
            &body,
            audit,
        )
        .await;
        return match result {
            Ok((action_ids, None)) => (
                StatusCode::OK,
                Json(StagedBatch {
                    status: "staged",
                    action_ids,
                }),
            )
                .into_response(),
            Ok((action_ids, Some(apply_job))) => (
                StatusCode::OK,
                Json(StagedBatchApplied {
                    status: "staged",
                    action_ids,
                    apply_job,
                }),
            )
                .into_response(),
            Err(error) => pg_err(error),
        };
    }
    let actions = merge_group_actions(&body, &principal.actor);
    let mut action_ids = Vec::with_capacity(actions.len());
    for action in &actions {
        match pg::stage_action(
            &client,
            &org_row.id,
            Some(d.id.as_str()),
            action,
            &principal.actor,
        )
        .await
        {
            Ok(id) => action_ids.push(id),
            Err(e) => return pg_err(e),
        }
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "steward.merge_group",
        &merge_group_audit(&body, action_ids.len()),
    )
    .await;
    if !body.apply_now {
        return (
            StatusCode::OK,
            Json(StagedBatch {
                status: "staged",
                action_ids,
            }),
        )
            .into_response();
    }
    let idem = format!("merge-group-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::OK,
            Json(StagedBatchApplied {
                status: "staged",
                action_ids,
                apply_job: job.id,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

const MAX_MERGE_MEMBERS: usize = 50;

fn merge_group_actions(body: &MergeGroupIn, actor: &str) -> Vec<Value> {
    let manual = body.review_id.is_none();
    let note = if manual {
        "manual merge (no detected group)"
    } else {
        "review merge dialog"
    };
    let mut actions: Vec<Value> = Vec::new();
    for record in &body.records {
        if record == &body.master {
            continue;
        }
        actions.push(json!({
            "type": "add_assertion",
            "kind": "always",
            "a": body.master,
            "b": record,
            "created_by": actor,
            "note": note,
        }));
    }
    actions.push(json!({
        "type": "protect_record",
        "record_key": body.master,
        "created_by": actor,
    }));
    for o in &body.overrides {
        actions.push(json!({
            "type": "override_field_by_record",
            "record_key": body.master,
            "attribute": o.attribute,
            // `clear: true` and a NULL value mean the same thing to the apply
            // arm; send value only when setting.
            "value": if o.clear { None } else { o.value.clone() },
            "created_by": actor,
        }));
    }
    if let Some(review_id) = &body.review_id {
        actions.push(json!({
            "type": "resolve_review",
            "review_id": review_id,
            "resolution": "match",
        }));
    }
    actions
}

fn merge_group_audit(body: &MergeGroupIn, actions: usize) -> Value {
    json!({
        "records": body.records.len(),
        "master": body.master,
        "overrides": body.overrides.len(),
        "action_ids": actions,
        "origin": if body.review_id.is_none() { "manual" } else { "review" },
    })
}

async fn stage_browser_merge_group(
    client: &mut tokio_postgres::Client,
    principal: &Principal,
    (org_id, org, dataset_id): (&str, &str, &str),
    body: &MergeGroupIn,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> Result<(Vec<String>, Option<String>), tokio_postgres::Error> {
    let tx = client.transaction().await?;
    let actions =
        insert_merge_group_actions(&tx, principal, (org_id, org, dataset_id), body).await?;
    let job = if body.apply_now {
        let key = format!("merge-group-apply:{}", er_ids::new_v7());
        let params = json!({"skip_ingest":true});
        Some(
            pg::enqueue(
                &tx,
                org_id,
                Some(dataset_id),
                "apply_corrections",
                0,
                Some(&key),
                Some(&params),
                principal.provenance(),
            )
            .await?
            .id,
        )
    } else {
        None
    };
    if let Some(audit) = audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if audit.is_some() {
        web_mutation_audit::ImpersonatedMutation::log_success();
    }
    Ok((actions, job))
}

async fn insert_merge_group_actions(
    tx: &tokio_postgres::Transaction<'_>,
    principal: &Principal,
    (org_id, org, dataset_id): (&str, &str, &str),
    body: &MergeGroupIn,
) -> Result<Vec<String>, tokio_postgres::Error> {
    let actions = merge_group_actions(body, &principal.actor);
    let mut action_ids = Vec::with_capacity(actions.len());
    let batch = serde_json::Value::Array(
        actions
            .into_iter()
            .map(|action| {
                let id = er_ids::new_v7();
                action_ids.push(id.clone());
                json!({"id":id,"action":action})
            })
            .collect(),
    );
    er_entities::staged_steward_action::create::stage_batch(
        tx,
        org_id,
        dataset_id,
        &batch,
        &principal.actor,
    )
    .await?;
    pg::audit(
        tx,
        &principal.actor,
        Some(org),
        None,
        "steward.merge_group",
        &merge_group_audit(body, action_ids.len()),
    )
    .await?;
    Ok(action_ids)
}

/// Whether either entity type has `attribute` as an overridable golden column:
/// the shape check before the dataset is known. [`dataset_overridable`] then
/// holds each attribute to the dataset's own type (#1370).
fn any_overridable(attribute: &str) -> bool {
    er_cli::PERSON_OVERRIDABLE_GOLDEN_ATTRS.contains(&attribute)
        || er_cli::ACCT_OVERRIDABLE_GOLDEN_ATTRS.contains(&attribute)
}

/// The overridable golden columns of a dataset's entity type.
fn dataset_overridable(entity_type: &str) -> &'static [&'static str] {
    if entity_type == "account" {
        &er_cli::ACCT_OVERRIDABLE_GOLDEN_ATTRS
    } else {
        &er_cli::PERSON_OVERRIDABLE_GOLDEN_ATTRS
    }
}

#[cfg(test)]
mod overridable_tests {
    use super::{any_overridable, dataset_overridable};

    /// #1370: an account dataset accepts its own golden columns and refuses the
    /// person-only ones; a person dataset is unchanged.
    #[test]
    fn each_entity_type_overrides_its_own_golden_columns() {
        for attr in ["company_name", "domain", "phone_e164", "addr_postal"] {
            assert!(dataset_overridable("account").contains(&attr), "{attr}");
            assert!(any_overridable(attr), "{attr}");
        }
        for attr in ["given_name", "birth_date", "addr_unit"] {
            assert!(!dataset_overridable("account").contains(&attr), "{attr}");
            assert!(dataset_overridable("person").contains(&attr), "{attr}");
        }
        assert!(!dataset_overridable("person").contains(&"company_name"));
        assert!(!any_overridable("survivorship_version"));
    }
}

#[derive(Deserialize)]
struct MassUpdateItem {
    entity_id: String,
    attribute: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    clear: bool,
}

#[derive(Deserialize)]
struct MassUpdateIn {
    items: Vec<MassUpdateItem>,
    #[serde(default)]
    apply_now: bool,
}

/// Steward+: stage golden field overrides across many entities in one window
/// (`POST /v1/orgs/{org}/datasets/{ds}/mass-update`). 1..=200 items; each sets (`value`) or
/// clears (`clear: true`) one golden field for one entity. With `apply_now` also
/// enqueues the drain (`apply_corrections`), which re-asssembles golden over the
/// staged overrides. Durable + auditable; the matcher/scores are untouched.
async fn mass_update(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, ds)): Path<(String, String)>,
    Json(body): Json<MassUpdateIn>,
) -> impl IntoResponse {
    mass_update_action(
        principal,
        state,
        (org, ds),
        body,
        RecordCorrectionOrigin::Api,
    )
    .await
}

async fn mass_update_action(
    principal: Principal,
    state: AppState,
    (org, ds): (String, String),
    body: MassUpdateIn,
    origin: RecordCorrectionOrigin<'_>,
) -> axum::response::Response {
    if let Err(e) = guard(&principal, &org, Role::Steward) {
        return e.into_response();
    }
    if body.items.is_empty() || body.items.len() > 200 {
        return detail_err(StatusCode::UNPROCESSABLE_ENTITY, "items must be 1..=200");
    }
    if !body
        .items
        .iter()
        .all(|i| !i.entity_id.is_empty() && any_overridable(&i.attribute))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "each item needs an entity_id and an attribute in the golden field set",
        );
    }
    let Some(dsn) = &state.dsn else {
        return detail_err(
            StatusCode::NOT_IMPLEMENTED,
            "steward actions require Postgres",
        );
    };
    let mut client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match pg::get_org(&client, &org).await {
        Ok(Some(o)) if o.state == "active" => o,
        Ok(Some(o)) => {
            return detail_err(
                StatusCode::CONFLICT,
                format!(
                    "org '{org}' is {}; steward actions are accepted only when active",
                    o.state
                ),
            );
        }
        Ok(None) => return detail_err(StatusCode::NOT_FOUND, format!("no org '{org}'")),
        Err(e) => return pg_err(e),
    };
    let d = match dataset_or_404(&client, &org_row, &ds).await {
        Ok(row) => row,
        Err(r) => return *r,
    };
    if let Some(i) = body
        .items
        .iter()
        .find(|i| !dataset_overridable(&d.entity_type).contains(&i.attribute.as_str()))
    {
        return detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "'{}' is not an overridable golden field of a {} dataset",
                i.attribute, d.entity_type
            ),
        );
    }
    if let RecordCorrectionOrigin::Browser(audit) = origin {
        let batch = match apply_browser_field_batch(
            &mut client,
            &principal,
            (&org_row.id, &org, &d.id),
            body,
            audit,
        )
        .await
        {
            Ok(batch) => batch,
            Err(error) => return pg_err(error),
        };
        let (action_ids, job) = batch;
        return match job {
            None => (
                StatusCode::OK,
                Json(StagedBatch {
                    status: "staged",
                    action_ids,
                }),
            )
                .into_response(),
            Some(apply_job) => (
                StatusCode::OK,
                Json(StagedBatchApplied {
                    status: "staged",
                    action_ids,
                    apply_job,
                }),
            )
                .into_response(),
        };
    }
    let mut action_ids = Vec::new();
    for item in &body.items {
        let action = field_update_action(item);
        match pg::stage_action(
            &client,
            &org_row.id,
            Some(d.id.as_str()),
            &action,
            &principal.actor,
        )
        .await
        {
            Ok(id) => action_ids.push(id),
            Err(e) => return pg_err(e),
        }
    }
    let _ = pg::audit(
        &client,
        &principal.actor,
        Some(&org),
        None,
        "steward.mass_update",
        &json!({ "count": action_ids.len() }),
    )
    .await;
    if !body.apply_now {
        return (
            StatusCode::OK,
            Json(StagedBatch {
                status: "staged",
                action_ids,
            }),
        )
            .into_response();
    }
    let idem = format!("mass-update-apply:{}", er_ids::new_v7());
    let params = json!({ "skip_ingest": true });
    match pg::enqueue(
        &client,
        &org_row.id,
        Some(d.id.as_str()),
        "apply_corrections",
        0,
        Some(&idem),
        Some(&params),
        principal.provenance(),
    )
    .await
    {
        Ok(job) => (
            StatusCode::OK,
            Json(StagedBatchApplied {
                status: "staged",
                action_ids,
                apply_job: job.id,
            }),
        )
            .into_response(),
        Err(e) => pg_err(e),
    }
}

fn field_update_action(item: &MassUpdateItem) -> Value {
    if item.clear {
        json!({
            "type": "clear_field",
            "entity_id": item.entity_id,
            "attribute": item.attribute,
        })
    } else {
        json!({
            "type": "override_field",
            "entity_id": item.entity_id,
            "attribute": item.attribute,
            "value": item.value,
        })
    }
}

async fn apply_browser_field_batch(
    client: &mut tokio_postgres::Client,
    principal: &Principal,
    (org_id, org, dataset_id): (&str, &str, &str),
    body: MassUpdateIn,
    audit: Option<&web_mutation_audit::ImpersonatedMutation>,
) -> Result<(Vec<String>, Option<String>), tokio_postgres::Error> {
    let tx = client.transaction().await?;
    let mut action_ids = Vec::with_capacity(body.items.len());
    for item in &body.items {
        action_ids.push(
            pg::stage_action(
                &tx,
                org_id,
                Some(dataset_id),
                &field_update_action(item),
                &principal.actor,
            )
            .await?,
        );
    }
    pg::audit(
        &tx,
        &principal.actor,
        Some(org),
        None,
        "steward.mass_update",
        &json!({ "count": action_ids.len() }),
    )
    .await?;
    let job_id = if body.apply_now {
        let key = format!("mass-update-apply:{}", er_ids::new_v7());
        let params = json!({ "skip_ingest": true });
        Some(
            pg::enqueue(
                &tx,
                org_id,
                Some(dataset_id),
                "apply_corrections",
                0,
                Some(&key),
                Some(&params),
                principal.provenance(),
            )
            .await?
            .id,
        )
    } else {
        None
    };
    if let Some(audit) = audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if audit.is_some() {
        web_mutation_audit::ImpersonatedMutation::log_success();
    }
    Ok((action_ids, job_id))
}

#[derive(Deserialize)]
struct KeyIn {
    role: String,
}

/// Admin+: mint an API key for the org, returning the plaintext ONCE
/// (`POST /v1/orgs/{org}/api-keys`). Needs the Postgres backend.
///
/// An org admin mints for their own org (another org's admin gets the
/// cross-org 404); the operator mints for any org. The minted role is capped
/// at the minter's own: no key outranks the principal that created it, and
/// no key is ever `operator` (422).
async fn create_key(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
    Json(body): Json<KeyIn>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(role) = Role::parse_key_role(&body.role) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "detail": format!("invalid role '{}'", body.role) })),
        )
            .into_response();
    };
    // The role ceiling. Unreachable for an admin today, since Admin is both
    // the minimum to mint and the highest mintable role, but it is stated
    // here so a future lower minting floor cannot quietly mint upward.
    if principal.role != Role::Operator && role > principal.role {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "detail": format!(
                    "cannot mint a {} key as {}",
                    role.as_str(),
                    principal.role.as_str()
                )
            })),
        )
            .into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "api keys require Postgres" })),
        )
            .into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::issue_key(&client, &org_row.id, role.as_str()).await {
        Ok((key_id, key)) => {
            // The id and the role, on the span and in the log. `key` (the
            // plaintext) goes into the response body and nowhere else.
            let span = tracing::Span::current();
            span.record(er_span::attr::KEY_ID, key_id.as_str());
            span.record(er_span::attr::KEY_ROLE, role.as_str());
            tracing::info!(org = %org, key_id = %key_id, role = role.as_str(), "api key issued");
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "key.issue",
                &json!({ "key_id": key_id, "role": role.as_str() }),
            )
            .await;
            (
                StatusCode::CREATED,
                Json(KeyIssued {
                    id: key_id,
                    key,
                    role: role.as_str(),
                }),
            )
                .into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// The org's API keys, newest first, revoked ones included.
#[derive(Serialize, utoipa::ToSchema)]
struct ApiKeyList {
    /// Metadata only: the wire form has no `key_hash`, and the plaintext was
    /// shown once at mint time and is not stored.
    keys: Vec<er_entities::api_key::ApiKeyWire>,
}

/// Admin+: list the org's API keys (`GET /v1/orgs/{org}/api-keys`), newest
/// first, revoked ones included. Never the hash, never the plaintext.
async fn list_keys(
    principal: Principal,
    State(state): State<AppState>,
    Path(org): Path<String>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "api keys require Postgres" })),
        )
            .into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    match er_entities::api_key::read::by_org(&client, &org_row.id).await {
        Ok(rows) => Json(ApiKeyList {
            keys: rows
                .iter()
                .map(er_entities::api_key::ApiKeyWire::from)
                .collect(),
        })
        .into_response(),
        Err(e) => pg_err(e),
    }
}

/// Admin+: revoke an API key, org-scoped and idempotent
/// (`DELETE /v1/orgs/{org}/api-keys/{key_id}`).
async fn revoke_key(
    principal: Principal,
    State(state): State<AppState>,
    Path((org, key_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(e) = guard(&principal, &org, Role::Admin) {
        return e.into_response();
    }
    let Some(dsn) = &state.dsn else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "detail": "api keys require Postgres" })),
        )
            .into_response();
    };
    let client = match connect_pg(dsn).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let org_row = match org_or_404(&client, &org).await {
        Ok(r) => r,
        Err(r) => return *r,
    };
    // History images record the acting principal (er.actor).
    let _ = pg::set_actor(&client, &principal.actor).await;
    match pg::revoke_key(&client, &key_id, &org_row.id).await {
        Ok(revoked) => {
            tracing::Span::current().record(er_span::attr::KEY_ID, key_id.as_str());
            tracing::info!(org = %org, key_id = %key_id, revoked, "api key revoked");
            let _ = pg::audit(
                &client,
                &principal.actor,
                Some(&org),
                None,
                "key.revoke",
                &json!({ "key_id": key_id, "revoked": revoked }),
            )
            .await;
            (StatusCode::OK, Json(KeyRevoked { revoked })).into_response()
        }
        Err(e) => pg_err(e),
    }
}

/// Build the control-plane router. `/healthz` is anonymous; every `/v1` route is
/// behind the bearer boundary.
///
/// Action endpoints are registered in the `/parent/{id}/action` sub-path form
/// (axum/matchit forbids a `{param}:action` segment); [`app`] wraps this with a
/// normalizer that also accepts the BFF's `{id}:action` spelling.
fn build_routes(state: AppState) -> Router {
    // Read before `state` is moved into `with_state`: the import route's body
    // limit is a layer, built here rather than per request.
    let max_import_bytes = state.max_import_bytes;
    let routes = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/v1/orgs", get(list_orgs).post(create_org))
        .route("/v1/email", post(send_email))
        .route("/v1/jobs", get(jobs_global))
        .route("/v1/audit", get(audit_global))
        .route("/v1/orgs/{org}", get(get_org).delete(delete_org))
        .route("/v1/orgs/{org}/audit", get(audit_index))
        .route(
            "/v1/orgs/{org}/resources",
            axum::routing::patch(update_resources),
        )
        // Python's `{org}:suspend` / `{org}:resume` actions become sub-paths
        // (matchit forbids a param+literal in one segment, as with job cancel).
        .route("/v1/orgs/{org}/usage", get(org_usage))
        .route(
            "/v1/orgs/{org}/ai-settings",
            get(get_ai_settings).put(set_ai_settings),
        )
        .route("/v1/orgs/{org}/ai-usage", get(ai_usage))
        .route(
            "/v1/orgs/{org}/allowance",
            axum::routing::patch(set_allowance),
        )
        .route("/v1/orgs/{org}/suspend", post(suspend_org))
        .route("/v1/orgs/{org}/resume", post(resume_org))
        .route(
            "/v1/orgs/{org}/datasets",
            get(list_datasets_route).post(create_dataset),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}",
            get(get_dataset_route)
                .patch(update_dataset)
                .delete(delete_dataset),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/suspend",
            post(suspend_dataset),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/resume", post(resume_dataset))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/jobs",
            post(create_job).get(list_jobs),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}", get(get_job))
        // axum/matchit requires a param to be a whole segment, so the Python
        // `{job_id}:cancel` action becomes a `/cancel` sub-path here.
        .route(
            "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/cancel",
            post(cancel_job),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/resume",
            post(resume_job),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks",
            get(list_job_tasks),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks/{task_id}/clear",
            post(clear_job_task),
        )
        // The §6.4 attempt channel (fallback-token flavour): machine-to-machine,
        // authenticated by the per-attempt token rather than a bearer
        // principal; in-namespace only once deployed (the BFF never forwards
        // /v1/internal/*, and tests/mcp_manifest.rs exempts the prefix).
        .route(
            "/v1/internal/attempts/{attempt_id}",
            get(attempt_work_order),
        )
        .route(
            "/v1/internal/attempts/{attempt_id}/start",
            post(attempt_start),
        )
        .route(
            "/v1/internal/attempts/{attempt_id}/heartbeat",
            post(attempt_heartbeat),
        )
        .route(
            "/v1/internal/attempts/{attempt_id}/finish",
            post(attempt_finish),
        )
        .route(
            "/v1/internal/attempts/{attempt_id}/remote",
            post(attempt_remote),
        )
        .route("/v1/orgs/{org}/api-keys", post(create_key).get(list_keys))
        .route(
            "/v1/orgs/{org}/api-keys/{key_id}",
            axum::routing::delete(revoke_key),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/models", get(models_index))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/models/versions",
            post(create_model_version),
        )
        // A sub-path, not `models:compile`: matchit cannot match a param and a
        // literal in one segment. The app()-level rewrite accepts the BFF's
        // `:compile` spelling and lands it here.
        .route(
            "/v1/orgs/{org}/datasets/{ds}/models/compile",
            post(compile_model_version),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}",
            get(get_model_version),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}/evaluation",
            get(model_version_evaluation),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}/activate",
            post(activate_model_version),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/source-activations",
            post(activate_source).layer(axum::extract::DefaultBodyLimit::max(
                max_import_bytes.saturating_add(128 * 1024),
            )),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/source-activations/{id}",
            get(source_activation_status),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/source-drafts",
            post(save_source_draft),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/config/versions",
            post(create_config_version).get(list_config_versions),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/config/versions/{version}",
            get(get_config_version),
        )
        // Python's `{version}:publish` action -> a `/publish` sub-path (matchit).
        .route(
            "/v1/orgs/{org}/datasets/{ds}/config/versions/{version}/publish",
            post(publish_config_version),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/config/validate",
            post(validate_config),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/survivorship/preview",
            post(survivorship_preview),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/config", get(active_config))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/sources",
            get(configured_sources),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/transforms/preview",
            post(transform_preview),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/lexicon",
            get(get_lexicon).put(put_lexicon),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/ignore-words",
            get(get_ignore_words).put(put_ignore_words),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/golden-records",
            get(golden_records_list),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}",
            get(golden_record_detail),
        )
        // Python's `{entity_id}:unmerge` action -> an `/unmerge` sub-path (matchit).
        .route(
            "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}/unmerge",
            post(unmerge_entity),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/metrics", get(org_metrics))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/distributions",
            get(distributions),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/data-quality",
            get(org_data_quality),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/duplicates",
            get(duplicates_list),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/match-scores",
            get(match_scores_list),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/match-preview",
            get(match_preview),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/blocking-estimate",
            get(blocking_estimate),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/resolve",
            post(resolve_record)
                .layer::<_, std::convert::Infallible>(axum::extract::DefaultBodyLimit::max(
                    RESOLVE_MAX_BODY_BYTES,
                ))
                .layer(Extension(ReuseKeyAuth)),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/ingest",
            post(push_records),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/records", get(records_by_key))
        .route("/v1/orgs/{org}/datasets/{ds}/reviews", get(reviews_list))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/ai-review",
            post(start_ai_review),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/ai-adjudications",
            get(ai_adjudications_list),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/undo-ai",
            post(undo_ai_decision),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/recommend",
            post(recommend_review),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/source-mapping",
            post(propose_source_mapping),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/source-analysis",
            post(analyse_source),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/config/explain",
            post(explain_config_rule),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/config/draft",
            post(draft_config_change),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/config/starter",
            post(propose_starter_config),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/profile/explain",
            post(narrate_profile),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}/enrich",
            post(enrich_golden_record),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/survivorship/suggest",
            post(suggest_survivorship),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/reviews/bulk-resolve",
            post(bulk_resolve_reviews),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/mass-update",
            post(mass_update),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/suppress",
            post(suppress_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/unsuppress",
            post(unsuppress_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/protect",
            post(protect_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/unprotect",
            post(unprotect_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/delete",
            post(delete_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/undelete",
            post(undelete_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/verify",
            post(verify_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/unverify",
            post(unverify_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/records/unmatch",
            post(unmatch_record_route),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}",
            get(review_detail),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/merge-group",
            get(review_merge_group),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/merges", post(merge_group))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/resolve",
            post(resolve_review),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/assertions",
            get(assertions_list).post(add_assertion),
        )
        // Python's `assertions:contradictions` -> a `/contradictions` sub-path.
        .route(
            "/v1/orgs/{org}/datasets/{ds}/assertions/contradictions",
            get(assertions_contradictions),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/assertions/{assertion_id}",
            axum::routing::delete(retract_assertion),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/staged", get(staged_count))
        // The upload needs its own body limit: axum's default (2 MiB) would
        // reject every real delivery, and the limit must be enforced by the
        // server rather than trusted from the BFF.
        .route(
            "/v1/orgs/{org}/datasets/{ds}/imports",
            get(imports_list)
                .post(upload_import)
                .layer(axum::extract::DefaultBodyLimit::max(max_import_bytes)),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/writeback/policies",
            get(list_writeback_policies).put(put_writeback_policy),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews",
            get(merge_previews_list),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/lead-conversions",
            get(list_lead_conversions),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/lead-conversions/decide",
            post(decide_lead_conversions),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/lead-conversions/apply",
            post(apply_lead_conversions),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/writeback/upsert-policies",
            get(list_upsert_policies).put(put_upsert_policy),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/upsert-previews",
            get(list_upsert_previews),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/upsert-previews/decide",
            post(decide_upsert_previews),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/upsert-previews/apply",
            post(apply_upsert_previews),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews/decide",
            post(decide_merge_previews),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/writeback/auto-approval",
            get(list_auto_approval).put(put_auto_approval),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews/apply",
            post(apply_merge_previews),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews/generate",
            post(generate_merge_previews),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}",
            get(merge_preview_detail),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/restore",
            get(get_merge_restore).post(restore_merge_preview),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/approve",
            post(approve_merge_preview),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/reject",
            post(reject_merge_preview),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/uploads", post(create_upload))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}",
            get(get_upload).delete(abort_upload),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}/parts/{part}",
            axum::routing::put(put_upload_part).layer(axum::extract::DefaultBodyLimit::max(
                max_import_bytes.min(uploads::MAX_PART_BYTES as usize),
            )),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}/complete",
            post(complete_upload),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/imports/recent",
            get(imports_recent),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/s3-ingest",
            get(s3_ingest_state),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/entity-links",
            post(create_entity_link),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/entity-links/{link_id}",
            axum::routing::delete(delete_entity_link),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/entities/{entity_id}/links",
            get(entity_links),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/runs", get(runs_list))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/runs/{run_id}/entity-events",
            get(run_entity_events),
        )
        .route("/v1/orgs/{org}/tags", get(tags_index).post(create_tag))
        .route(
            "/v1/orgs/{org}/tags/{tag_id}",
            axum::routing::delete(retire_tag),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/apply",
            post(apply_tag),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/taggings", get(taggings_index))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/unapply",
            post(unapply_tag),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/subjects",
            get(tag_subjects),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/merge-plans", get(merge_plans))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/schedules",
            get(schedules_index).post(create_schedule),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/labeling/next",
            get(labeling_next),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/labels",
            post(create_label).get(labels_list),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/insights", get(insights))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/insights/sources",
            get(insight_sources),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/quality", get(quality))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/profile",
            get(dataset_profile).post(dataset_profile_run),
        )
        .route("/v1/orgs/{org}/datasets/{ds}/exports", post(create_export))
        .route(
            "/v1/orgs/{org}/datasets/{ds}/exports/{export_id}",
            get(export_status),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/exports/{export_id}/download",
            get(export_download),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/segments",
            get(segments_catalog),
        )
        .route(
            "/v1/orgs/{org}/webhooks/deliveries",
            get(webhook_deliveries),
        )
        .route(
            "/v1/orgs/{org}/webhooks/events",
            get(webhook_events_catalog),
        )
        .route(
            "/v1/orgs/{org}/webhooks",
            get(webhooks_index).post(create_webhook),
        )
        .route(
            "/v1/orgs/{org}/webhooks/{webhook_id}",
            axum::routing::delete(delete_webhook),
        )
        .route(
            "/v1/orgs/{org}/connections",
            get(connections_index).post(create_connection),
        )
        .route(
            "/v1/orgs/{org}/connections/aws-principal",
            get(connections_aws_principal),
        )
        .route(
            "/v1/orgs/{org}/connections/{connection_id}/writeback-authorization",
            get(get_writeback_authorization)
                .post(start_writeback_authorization)
                .delete(revoke_writeback_authorization),
        )
        .route(
            "/v1/orgs/{org}/connections/{connection_id}/writeback-authorization/complete",
            post(complete_writeback_authorization),
        )
        .route(
            "/v1/orgs/{org}/connections/{connection_id}/test",
            post(test_connection),
        )
        .route(
            "/v1/orgs/{org}/connections/{connection_id}",
            get(connection_detail)
                .patch(patch_connection)
                .delete(delete_connection),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/bindings",
            get(bindings_index).post(create_binding),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}",
            get(binding_detail)
                .patch(patch_binding)
                .delete(delete_binding),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}/deliveries",
            get(binding_deliveries).post(create_delivery),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/extract",
            post(dataset_extract_run),
        )
        .route(
            "/v1/orgs/{org}/datasets/{ds}/schedules/{schedule_id}",
            axum::routing::patch(update_schedule).delete(delete_schedule),
        )
        .merge(web_identities::routes())
        .merge(web_impersonation::routes())
        .merge(web_invitations::routes())
        .merge(web_members::routes())
        .merge(web_unmerge::routes())
        .merge(web_merge::routes())
        .merge(web_session::routes())
        .merge(web_sso::routes())
        .merge(web_signup::routes())
        .merge(web_password::routes())
        .merge(browser_api::pricing_routes())
        .with_state(state);
    trace_routes(routes)
}

fn trace_routes(routes: Router) -> Router {
    routes
        // INSIDE the router, which is the whole point: `MatchedPath` is
        // inserted before a route service runs, so a layer here sees the route
        // TEMPLATE (`/v1/orgs/{org}/jobs`) rather than the populated path. The
        // `:action` normalizer in `app` is pre-routing and cannot. See the
        // `telemetry` module.
        //
        // Order note: in axum the LAST `.layer` is the outermost, so request-id
        // minting wraps the trace layer and an id exists before a span is made.
        .layer(
            tower_http::trace::TraceLayer::new_for_http()
                .make_span_with(telemetry::make_span)
                .on_request(())
                .on_response(telemetry::on_response)
                .on_failure(telemetry::on_failure),
        )
        .layer(tower_http::request_id::PropagateRequestIdLayer::x_request_id())
        .layer(tower_http::request_id::SetRequestIdLayer::x_request_id(
            tower_http::request_id::MakeRequestUuid,
        ))
}

/// The action verbs the BFF appends as `{id}:action`, each mapping to a
/// `{id}/action` sub-path route on this server.
const ACTION_VERBS: [&str; 11] = [
    "unmerge",
    "resolve",
    "cancel",
    "resume",
    "publish",
    "bulk-resolve",
    "contradictions",
    "suspend",
    // The model registry's two actions, so `models:compile` and
    // `.../versions/3:activate` reach their `/compile` and `/activate` routes.
    "activate",
    "compile",
    // `records:ingest`, the JSON push.
    "ingest",
];

/// Rewrite a Python-style `{id}:action` path into the `{id}/action` sub-path this
/// server routes on. Splits the LAST segment on its LAST `:` and only rewrites
/// when the suffix is one of the known action verbs — so an id that itself contains
/// colons (an unencoded `review_id` like `gray_band:crm:C001:webforms:W006`) is
/// left alone, while the BFF's encoded `{id}:action` (the id's own colons arrive
/// as `%3A`) is normalized. Returns `None` when no rewrite applies.
///
/// Public so the mock-contract gate (`tests/mock_contract.rs`) can normalize the
/// frontend mock's `:action` spellings through this exact rule instead of a copy
/// of it that could drift.
pub fn rewrite_action_path(path: &str) -> Option<String> {
    let (prefix, last) = path.rsplit_once('/')?;
    let (head, action) = last.rsplit_once(':')?;
    if !ACTION_VERBS.contains(&action) {
        return None;
    }
    Some(format!("{prefix}/{head}/{action}"))
}

/// The control-plane service: `build_routes`, wrapped so the BFF's
/// `{id}:action` spelling is accepted alongside the native `{id}/action`
/// sub-path. The rewrite must happen BEFORE routing (an unknown `:action` path
/// matches no route), so it sits in an outer service that normalizes the URI and
/// defers to the inner router — not a `Router::layer`, which runs post-routing.
pub fn app(state: AppState) -> Router {
    let inner = build_routes(state);
    Router::new().fallback_service(tower::service_fn(move |mut req: Request<Body>| {
        let inner = inner.clone();
        async move {
            if let Some(new_path) = rewrite_action_path(req.uri().path()) {
                let pq = match req.uri().query() {
                    Some(q) => format!("{new_path}?{q}"),
                    None => new_path,
                };
                if let Ok(pq) = pq.parse::<axum::http::uri::PathAndQuery>() {
                    let mut parts = req.uri().clone().into_parts();
                    parts.path_and_query = Some(pq);
                    if let Ok(uri) = axum::http::Uri::from_parts(parts) {
                        *req.uri_mut() = uri;
                    }
                }
            }
            // Router's Service error is Infallible, so this never returns Err.
            inner.oneshot(req).await
        }
    }))
}

/// Build the server state from the environment: the operator bearer
/// (`ER_OPERATOR_TOKEN`) and, if `ER_PG_DSN` is set, the Postgres job-queue
/// backend (otherwise the in-memory store).
#[must_use]
pub async fn state_from_env() -> AppState {
    let operator = std::env::var("ER_OPERATOR_TOKEN").unwrap_or_default();
    let state = match std::env::var("ER_PG_DSN") {
        Ok(dsn) if !dsn.is_empty() => AppState::with_pg(operator, dsn),
        _ => AppState::new(operator),
    };
    // Present only when this process runs as a pod; locally the attempt
    // channel stays fallback-token-only.
    let mut state = state
        .with_sa_verifier(satoken::Verifier::in_cluster())
        .with_accepted_config_pin_writes(source_activation::pin_writes_enabled());
    state.duckfleet_reads = duckfleet_reads::Config::from_lookup(|name| std::env::var(name).ok());
    state = state.with_web_signin(|name| std::env::var(name).ok());
    state.contact_queue_url = std::env::var("ER_CONTACT_EVENT_QUEUE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty());
    // Async because a SES backend resolves credentials at construction; `off`
    // and `log` do not await anything.
    state
        .with_web_public_base_url(std::env::var("ERWEB_PUBLIC_BASE_URL").unwrap_or_default())
        .with_mail(mail::Mailer::from_env().await)
        .with_provision(provision::Profile::from_env())
        .with_ai({
            let deployment = ai_review::Deployment::from_env();
            if let Err(why) = &deployment {
                tracing::error!(reason = %why, "the AI provider is misconfigured; AI operations will report it");
            }
            deployment
        })
        .with_aws_principal({
            let principal = connections::AwsPrincipal::from_env_value(
                std::env::var(connections::AWS_PRINCIPAL_ENV).ok().as_deref(),
            );
            if let Err(why) = &principal {
                tracing::error!(reason = %why, "the AWS principal is misconfigured; S3 connections will report it");
            }
            principal
        })
        .with_salesforce_redirects(
            std::env::var("ER_SF_OAUTH_REDIRECT_URIS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map(str::to_string)
                .collect(),
        )
}

#[cfg(test)]
mod evaluation_tests {
    use super::{confusion_metrics, label_evaluation};
    use er_entities::pair_label::PairLabel;

    /// A label on an arbitrary pair. `score` of `None` is a label recorded with
    /// no score in front of the labeller.
    fn label(
        verdict: &str,
        origin: &str,
        model_version: Option<&str>,
        score: Option<f64>,
    ) -> PairLabel {
        PairLabel {
            id: format!("l-{verdict}-{origin}-{score:?}"),
            org_id: "o1".into(),
            dataset_id: "d1".into(),
            rec_a_key: "a".into(),
            rec_b_key: "b".into(),
            verdict: verdict.into(),
            origin: origin.into(),
            labeled_by: "steward@example.com".into(),
            model_version: model_version.map(ToString::to_string),
            score_at_label: score,
            note: None,
            // Fixed rather than `now()`: nothing here reads the timestamps, and
            // a constant keeps the fixture deterministic.
            created_at: "2026-01-01T00:00:00Z".parse().expect("a fixed timestamp"),
            updated_at: "2026-01-01T00:00:00Z".parse().expect("a fixed timestamp"),
        }
    }

    #[test]
    fn a_ratio_with_no_denominator_is_null_not_zero() {
        // The distinction a steward acts on: "got every positive wrong" vs
        // "made no positive predictions at all".
        let m = serde_json::to_value(confusion_metrics(0, 0, 3, 5)).unwrap();
        assert!(m["precision"].is_null(), "{m}");
        assert_eq!(m["recall"], serde_json::json!(0.0));
        assert!(m["f1"].is_null(), "{m}");
        let empty = serde_json::to_value(confusion_metrics(0, 0, 0, 0)).unwrap();
        assert!(empty["accuracy"].is_null(), "{empty}");
    }

    #[test]
    fn a_perfect_separation_scores_one() {
        let labels = vec![
            label("match", "human", Some("v1"), Some(0.99)),
            label("match", "human", Some("v1"), Some(0.96)),
            label("no_match", "human", Some("v1"), Some(0.10)),
        ];
        let out = serde_json::to_value(label_evaluation(&labels, "v1", 0.95)).unwrap();
        assert_eq!(out["overall"]["precision"], serde_json::json!(1.0));
        assert_eq!(out["overall"]["recall"], serde_json::json!(1.0));
        assert_eq!(out["overall"]["f1"], serde_json::json!(1.0));
        assert_eq!(out["counts"]["evaluable"], serde_json::json!(3));
    }

    #[test]
    fn the_threshold_moves_the_matrix() {
        let labels = vec![
            label("match", "human", Some("v1"), Some(0.80)),
            label("no_match", "human", Some("v1"), Some(0.70)),
        ];
        // At 0.95 neither is predicted a match: one false negative, one true
        // negative, and no positive predictions at all.
        let strict = serde_json::to_value(label_evaluation(&labels, "v1", 0.95)).unwrap();
        assert!(strict["overall"]["precision"].is_null(), "{strict}");
        assert_eq!(strict["overall"]["fn"], serde_json::json!(1));
        // At 0.5 both are: one true positive, one false positive.
        let loose = serde_json::to_value(label_evaluation(&labels, "v1", 0.5)).unwrap();
        assert_eq!(loose["overall"]["tp"], serde_json::json!(1));
        assert_eq!(loose["overall"]["fp"], serde_json::json!(1));
        assert_eq!(loose["overall"]["precision"], serde_json::json!(0.5));
    }

    #[test]
    fn another_versions_labels_are_not_counted() {
        // The trap this guards: filtering on the integer `version` instead of
        // the `model_version_label` matches nothing, and a run of this endpoint
        // would report an honest but useless "0 labels" for every version.
        let labels = vec![
            label("match", "human", Some("v1"), Some(0.99)),
            label("no_match", "human", Some("v2"), Some(0.99)),
        ];
        let out = serde_json::to_value(label_evaluation(&labels, "v1", 0.95)).unwrap();
        assert_eq!(out["counts"]["labels_for_version"], serde_json::json!(1));
        assert_eq!(out["overall"]["tp"], serde_json::json!(1));
        assert_eq!(out["overall"]["fp"], serde_json::json!(0));
    }

    #[test]
    fn an_unscored_label_is_excluded_and_counted() {
        // Every `reviewer`-origin label is unscored by construction (resolving a
        // review has no probability in front of the human), so this is the
        // normal case rather than an edge one.
        let labels = vec![
            label("match", "human", Some("v1"), Some(0.99)),
            label("match", "reviewer", Some("v1"), None),
            label("dismiss", "human", Some("v1"), Some(0.40)),
        ];
        let out = serde_json::to_value(label_evaluation(&labels, "v1", 0.95)).unwrap();
        assert_eq!(out["counts"]["labels_for_version"], serde_json::json!(3));
        assert_eq!(out["counts"]["evaluable"], serde_json::json!(1));
        assert_eq!(out["counts"]["no_score"], serde_json::json!(1));
        assert_eq!(out["counts"]["not_a_verdict"], serde_json::json!(1));
    }

    #[test]
    fn metrics_are_split_by_origin() {
        // E10b's rule: an accuracy number must say whose labels it was measured
        // against. An origin with no evaluable label is absent rather than
        // present-and-null, so the reader cannot mistake it for a measurement.
        let labels = vec![
            label("match", "human", Some("v1"), Some(0.99)),
            label("no_match", "llm", Some("v1"), Some(0.99)),
        ];
        let out = serde_json::to_value(label_evaluation(&labels, "v1", 0.95)).unwrap();
        assert_eq!(
            out["by_origin"]["human"]["precision"],
            serde_json::json!(1.0)
        );
        assert_eq!(out["by_origin"]["llm"]["precision"], serde_json::json!(0.0));
        assert!(out["by_origin"].get("reviewer").is_none(), "{out}");
        // The overall figure mixes them, which is why the split exists.
        assert_eq!(out["overall"]["precision"], serde_json::json!(0.5));
    }

    #[test]
    fn the_curve_spans_the_range_and_is_monotone_in_recall() {
        let labels = vec![
            label("match", "human", Some("v1"), Some(0.9)),
            label("match", "human", Some("v1"), Some(0.5)),
            label("no_match", "human", Some("v1"), Some(0.1)),
        ];
        let out = serde_json::to_value(label_evaluation(&labels, "v1", 0.95)).unwrap();
        let curve = out["curve"].as_array().expect("curve").clone();
        assert_eq!(curve.len(), 21);
        assert_eq!(curve[0]["threshold"], serde_json::json!(0.0));
        assert_eq!(curve[20]["threshold"], serde_json::json!(1.0));
        // Raising the threshold can only predict fewer matches, so recall is
        // non-increasing. A curve that wobbles means the matrix is wrong.
        let recalls: Vec<f64> = curve
            .iter()
            .map(|p| p["recall"].as_f64().unwrap_or(0.0))
            .collect();
        for pair in recalls.windows(2) {
            assert!(
                pair[1] <= pair[0],
                "recall rose across thresholds: {recalls:?}"
            );
        }
    }

    #[test]
    fn no_labels_for_a_version_reports_nothing_rather_than_zero() {
        let out = serde_json::to_value(label_evaluation(&[], "v1", 0.95)).unwrap();
        assert_eq!(out["counts"]["evaluable"], serde_json::json!(0));
        assert!(out["overall"]["precision"].is_null(), "{out}");
        assert!(out["overall"]["accuracy"].is_null(), "{out}");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ACTING_USER_MAX, acceptable_traceparent, compose_actor, forwarded_actor,
        forwarded_traceparent, rewrite_action_path,
    };

    /// Build request parts carrying the given `x-acting-user` value.
    fn parts_with(header: Option<&str>) -> axum::http::request::Parts {
        let mut builder = axum::http::Request::builder().uri("/");
        if let Some(value) = header {
            builder = builder.header(super::ACTING_USER_HEADER, value);
        }
        builder.body(()).unwrap().into_parts().0
    }

    /// Build request parts carrying the given `traceparent` value.
    fn parts_with_traceparent(header: Option<&str>) -> axum::http::request::Parts {
        let mut builder = axum::http::Request::builder().uri("/");
        if let Some(value) = header {
            builder = builder.header(super::TRACEPARENT_HEADER, value);
        }
        builder.body(()).unwrap().into_parts().0
    }

    /// A well-formed context the BFF would send.
    const GOOD_TRACEPARENT: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

    #[test]
    fn a_well_formed_traceparent_is_stored_verbatim() {
        assert_eq!(
            forwarded_traceparent(&parts_with_traceparent(Some(GOOD_TRACEPARENT))).as_deref(),
            Some(GOOD_TRACEPARENT)
        );
        // Surrounding whitespace is trimmed, not rejected — same rule as the
        // acting-user header, because the same proxies add the same padding.
        assert_eq!(
            forwarded_traceparent(&parts_with_traceparent(Some(
                "  00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01  "
            )))
            .as_deref(),
            Some(GOOD_TRACEPARENT)
        );
        // Absent: a null trace_context, which is exactly today's behaviour.
        assert!(forwarded_traceparent(&parts_with_traceparent(None)).is_none());
        // The sampled flag is not interpreted here — an unsampled context is
        // still a valid parent, and the sampling decision belongs to the
        // collector, not to whether we record the link.
        assert!(
            forwarded_traceparent(&parts_with_traceparent(Some(
                "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-00"
            )))
            .is_some()
        );
    }

    #[test]
    fn a_malformed_traceparent_is_ignored_rather_than_stored() {
        assert!(acceptable_traceparent(GOOD_TRACEPARENT));

        for (bad, why) in [
            ("", "empty"),
            ("not-a-traceparent", "wrong shape"),
            // All-zero trace and span ids are invalid per the W3C spec; storing
            // one would produce a trace nothing can ever be joined to.
            (
                "00-00000000000000000000000000000000-00f067aa0ba902b7-01",
                "zero trace id",
            ),
            (
                "00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01",
                "zero span id",
            ),
            // `ff` is forbidden by the spec.
            (
                "ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
                "forbidden version",
            ),
            // A future version may carry fields we would be guessing at.
            (
                "01-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
                "unknown version",
            ),
            // Uppercase hex would let one context arrive as two distinct strings.
            (
                "00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01",
                "uppercase",
            ),
            (
                "00-4bf92f3577b34da6a3ce929d0e0e473-00f067aa0ba902b7-01",
                "short trace id",
            ),
            (
                "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01-extra",
                "trailing field",
            ),
            (
                "00-4bf92f3577b34da6a3ce929d0e0e47g6-00f067aa0ba902b7-01",
                "non-hex",
            ),
        ] {
            assert!(!acceptable_traceparent(bad), "{why} should be refused");
            assert!(
                forwarded_traceparent(&parts_with_traceparent(Some(bad))).is_none(),
                "{why} should not reach the column"
            );
        }
    }

    #[test]
    fn the_recorded_actor_names_the_person_and_the_credential() {
        // The format `proxy.ts` documents: "user:<email> via key:…". Both halves
        // matter — the person is who to ask about a decision, the credential is
        // how the request got in, and a forged name cannot hide the latter.
        assert_eq!(
            compose_actor("key:01ABC", Some("steward@acme.dev".to_string())),
            "user:steward@acme.dev via key:01ABC"
        );
        assert_eq!(
            compose_actor("operator", Some("root@er.dev".to_string())),
            "user:root@er.dev via operator"
        );
        // No header: exactly the previous behaviour, so a direct API caller's
        // audit rows are unchanged.
        assert_eq!(compose_actor("key:01ABC", None), "key:01ABC");
        assert_eq!(compose_actor("operator", None), "operator");
    }

    #[test]
    fn an_unusable_acting_user_is_ignored_rather_than_trusted() {
        assert_eq!(
            forwarded_actor(&parts_with(Some("steward@acme.dev"))).as_deref(),
            Some("steward@acme.dev")
        );
        // Surrounding whitespace is trimmed, not rejected.
        assert_eq!(
            forwarded_actor(&parts_with(Some("  steward@acme.dev  "))).as_deref(),
            Some("steward@acme.dev")
        );
        // Absent, empty, or whitespace-only: fall back to the credential.
        assert!(forwarded_actor(&parts_with(None)).is_none());
        assert!(forwarded_actor(&parts_with(Some(""))).is_none());
        assert!(forwarded_actor(&parts_with(Some("   "))).is_none());
        // A space would let a caller pass off "x via key:other" as one actor,
        // and a quote or backslash would need escaping wherever the actor is
        // embedded. Refused rather than sanitised: a name that needed rewriting
        // is not a name worth recording. Asserted through a real header, since
        // these are all values a header may legally carry.
        for bad in ["ada admin", "ada\tadmin", "\"ada\"", "ada\\admin"] {
            assert!(
                forwarded_actor(&parts_with(Some(bad))).is_none(),
                "{bad:?} must not reach the audit trail"
            );
        }
        // Bounded: an email, not an essay.
        let long = "a".repeat(ACTING_USER_MAX + 1);
        assert!(forwarded_actor(&parts_with(Some(&long))).is_none());
        let at_limit = "a".repeat(ACTING_USER_MAX);
        assert!(forwarded_actor(&parts_with(Some(&at_limit))).is_some());
    }

    /// CRLF is refused by the predicate, and the reason it is tested HERE rather
    /// than through a header is itself the finding: `http::Request::builder()`
    /// will not construct a header value containing `\n` or `\r` — it returns
    /// `InvalidHeaderValue` — so log-forging through this header is already
    /// impossible one layer below us. The predicate still rejects them, because
    /// a rule that depends on a neighbour's behaviour for its safety should say
    /// so and then not rely on it.
    #[test]
    fn control_characters_are_refused_though_a_header_cannot_carry_them() {
        for bad in ["ada\nadmin@acme.dev", "ada\radmin", "ada\0admin"] {
            assert!(!super::acceptable_actor(bad), "{bad:?} must be refused");
            assert!(
                axum::http::Request::builder()
                    .uri("/")
                    .header(super::ACTING_USER_HEADER, bad)
                    .body(())
                    .is_err()
                    || !bad.contains(['\n', '\r']),
                "the http layer should refuse to build {bad:?} as a header"
            );
        }
    }

    #[test]
    fn rewrites_every_action_spelling_the_bff_uses() {
        let cases = [
            (
                "/v1/orgs/acme/golden-records/E1:unmerge",
                "/v1/orgs/acme/golden-records/E1/unmerge",
            ),
            (
                "/v1/orgs/acme/reviews/r1:resolve",
                "/v1/orgs/acme/reviews/r1/resolve",
            ),
            (
                "/v1/orgs/acme/jobs/J1:cancel",
                "/v1/orgs/acme/jobs/J1/cancel",
            ),
            (
                "/v1/orgs/acme/jobs/J1:resume",
                "/v1/orgs/acme/jobs/J1/resume",
            ),
            (
                "/v1/orgs/acme/config/versions/3:publish",
                "/v1/orgs/acme/config/versions/3/publish",
            ),
            (
                "/v1/orgs/acme/reviews:bulk-resolve",
                "/v1/orgs/acme/reviews/bulk-resolve",
            ),
            (
                "/v1/orgs/acme/assertions:contradictions",
                "/v1/orgs/acme/assertions/contradictions",
            ),
            ("/v1/orgs/acme:suspend", "/v1/orgs/acme/suspend"),
            ("/v1/orgs/acme:resume", "/v1/orgs/acme/resume"),
        ];
        for (input, want) in cases {
            assert_eq!(rewrite_action_path(input).as_deref(), Some(want), "{input}");
        }
    }

    #[test]
    fn leaves_a_percent_encoded_id_colon_intact() {
        // The BFF percent-encodes ids, so `crm:C001` arrives as `crm%3AC001`; the
        // only literal `:` is the action delimiter.
        assert_eq!(
            rewrite_action_path("/v1/orgs/acme/golden-records/crm%3AC001:unmerge").as_deref(),
            Some("/v1/orgs/acme/golden-records/crm%3AC001/unmerge"),
        );
    }

    #[test]
    fn leaves_non_action_paths_unchanged() {
        for p in [
            "/healthz",
            "/v1/orgs",
            "/v1/orgs/acme/jobs/J1",
            "/v1/orgs/acme/golden-records/E1",
            // An unencoded review_id full of colons, with NO trailing action verb:
            // the last `:` suffix (`W006`) isn't an action, so it's left intact.
            "/v1/orgs/acme/reviews/gray_band:crm:C001:webforms:W006",
            // A sub-path action is already normalized — unchanged.
            "/v1/orgs/acme/reviews/gray_band:crm:C001:webforms:W006/resolve",
        ] {
            assert_eq!(rewrite_action_path(p), None, "{p}");
        }
    }

    #[test]
    fn rewrites_an_action_on_an_id_that_itself_has_colons() {
        // The BFF encodes the review_id, so its colons arrive as %3A and the only
        // bare `:` is the action delimiter — the rewrite peels just the action.
        assert_eq!(
            rewrite_action_path(
                "/v1/orgs/acme/reviews/gray_band%3Acrm%3AC001%3Awebforms%3AW006:resolve"
            )
            .as_deref(),
            Some("/v1/orgs/acme/reviews/gray_band%3Acrm%3AC001%3Awebforms%3AW006/resolve"),
        );
    }
}

#[cfg(test)]
mod response_shape_tests {
    //! #864: a typed response must carry exactly what the `json!` it replaced
    //! did. serde_json here has no `preserve_order`, so a `json!` object emits
    //! its keys sorted while a struct emits them in declaration order: the
    //! guarantee is equality of the parsed value, and byte equality where the
    //! struct's fields are already in sorted order.
    use super::{
        AppState, ClearAccepted, DatasetCreated, DatasetProvisioning, DatasetView, Job, JobList,
        LabelBand, LabelCoverage, LabelOrigins, OrgCreated, OrgItem, OrgProvisioned, OrgView,
        ResumeAccepted, ReviewMergeGroup, Staged, StagedApplied, StagedBatch, StagedBatchApplied,
        UnmergeApplied, UnmergeStaged, enqueue_traced, label_coverage, resources_of,
    };
    use super::{
        AttemptRetried, EmailAccepted, ModelSummary, PreviewPairView, SalesforceConnectionItem,
        model_summary,
    };
    use super::{
        ConfigDraftCreated, ConfigPublished, ConfigVersionItem, ConfigVersionView, Lexicon,
        LexiconSaved, lexicon_pairs, pg,
    };
    use super::{ContradictionItem, ContradictionList};
    use super::{
        Deleted, KeyIssued, KeyRevoked, SCHEDULABLE_KINDS, SCHEDULE_PARAM_KEYS, ScheduleCreated,
        ScheduleItem, ScheduleToggled, WebhookCreated, WebhookEventCatalog, WebhookEventItem,
        WebhookItem, schedule_params_view, webhook,
    };
    use super::{
        DeliveryAccepted, EntityLinkDeleted, RecordsByKey, StagedRecords, StagedRecordsApplied,
        UnmatchApplied, UnmatchStaged,
    };
    use super::{
        StagedCount, TagApplied, TagList, TagRemoved, TagRetired, TagSubjects, TaggingList,
    };
    use er_entities::job::JobWire;
    use serde_json::json;

    fn job() -> Job {
        let state = AppState::new("operator-token".to_string());
        let mut job = enqueue_traced(&state, "org", "run_all", 5, Some("00-trace-01"));
        // Every nullable column populated in one, so a dropped field shows.
        job.dataset_id = Some("ds".into());
        job.params = json!({"segment": "s", "n": 1.5});
        job.run_id = Some("run".into());
        job.error_class = Some("config".into());
        job.started_at = Some(job.created_at);
        job
    }

    /// #1365: resolve takes one record. A record over the limit is a 413 from
    /// the handler (before any lake or Postgres work), and a body over the
    /// route limit is a 413 from the extractor.
    #[tokio::test]
    async fn resolve_refuses_an_oversized_record_and_body() {
        use tower::ServiceExt as _;
        let call = |body: String| async move {
            super::app(AppState::new("op-secret".to_string()))
                .oneshot(
                    axum::http::Request::builder()
                        .method("POST")
                        .uri("/v1/orgs/acme/datasets/default/resolve")
                        .header("authorization", "Bearer op-secret")
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap()
                .status()
        };
        let record =
            |n: usize| json!({"source": "crm", "record": {"note": "x".repeat(n)}}).to_string();
        assert_eq!(
            call(record(super::RESOLVE_MAX_RECORD_BYTES + 1)).await,
            axum::http::StatusCode::PAYLOAD_TOO_LARGE,
            "an oversized record"
        );
        assert_eq!(
            call(record(super::RESOLVE_MAX_BODY_BYTES + 1)).await,
            axum::http::StatusCode::PAYLOAD_TOO_LARGE,
            "an oversized body"
        );
        // Under the limit it reaches the next check: no Postgres here, so 501.
        assert_eq!(
            call(record(100)).await,
            axum::http::StatusCode::NOT_IMPLEMENTED,
            "a normal record passes the size checks"
        );
    }

    /// #871: a model whose evidence prefixes differ from the defaults is
    /// refused with a 422 before any Postgres work; the stock model passes.
    #[tokio::test]
    async fn a_model_with_custom_evidence_prefixes_is_refused() {
        use tower::ServiceExt as _;
        let stock = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../fixtures/static/model_test_v1.json"
        ))
        .unwrap();
        let call = |model_json: String| async move {
            let resp = super::app(AppState::new("op-secret".to_string()))
                .oneshot(
                    axum::http::Request::builder()
                        .method("POST")
                        .uri("/v1/orgs/acme/datasets/default/models/versions")
                        .header("authorization", "Bearer op-secret")
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(
                            json!({"model_json": model_json, "model_version_label": "v9"})
                                .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let body = axum::body::to_bytes(resp.into_body(), 1 << 20)
                .await
                .unwrap();
            (status, String::from_utf8_lossy(&body).into_owned())
        };
        let mut custom: serde_json::Value = serde_json::from_str(&stock).unwrap();
        custom["match_weight_column_prefix"] = json!("weight_");
        let (status, body) = call(custom.to_string()).await;
        assert_eq!(
            status,
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "{body}"
        );
        assert!(body.contains("match_weight_column_prefix"), "{body}");
        // The stock model passes the prefix check and reaches the next one:
        // no Postgres here, so the registry is unavailable.
        let (status, body) = call(stock).await;
        assert_ne!(
            status,
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "{body}"
        );
    }

    #[test]
    fn a_job_serializes_to_the_same_value_as_its_wire() {
        for job in [
            job(),
            enqueue_traced(&AppState::new("t".into()), "o", "train", 0, None),
        ] {
            assert_eq!(json!(job), json!(JobWire::from(&job)));
        }
    }

    #[test]
    fn job_lists_keep_their_wrapper_and_their_rows() {
        let jobs = vec![job(), job()];
        let wires = || jobs.iter().map(JobWire::from).collect();
        assert_eq!(json!({ "jobs": jobs }), json!(JobList { jobs: wires() }));
        let refs: Vec<&Job> = jobs.iter().collect();
        assert_eq!(json!({ "jobs": refs }), json!(JobList { jobs: wires() }));
        let global: Vec<JobWire> = jobs.iter().map(JobWire::from).collect();
        assert_eq!(json!(jobs), json!(global));
    }

    #[test]
    fn org_and_dataset_bodies_carry_the_same_values() {
        let env = json!({"ER_DUCKDB_THREADS": "4", "ER_DUCKDB_MEMORY_LIMIT": "2GB"});
        assert_eq!(
            json!({ "duckdb_threads": 4, "duckdb_memory_limit": "2GB" }),
            json!(resources_of(&env))
        );
        assert_eq!(
            json!({ "duckdb_threads": null, "duckdb_memory_limit": null }),
            json!(resources_of(&json!({})))
        );
        assert_eq!(
            json!({
                "id": "o1", "name": "acme", "state": "active",
                "active_config_version": 3, "drop_root": null,
                "resources": { "duckdb_threads": 4, "duckdb_memory_limit": "2GB" },
            }),
            json!(OrgView {
                id: "o1".into(),
                name: "acme".into(),
                state: "active".into(),
                active_config_version: Some(3),
                drop_root: None,
                resources: resources_of(&env),
            })
        );
        assert_eq!(
            json!({ "id": "o1", "name": "acme", "state": "active",
                    "active_config_version": null, "created_at": "t" }),
            json!(OrgItem {
                id: "o1".into(),
                name: "acme".into(),
                state: "active".into(),
                active_config_version: None,
                created_at: "t".into(),
            })
        );
        assert_eq!(
            json!({
                "name": "acme", "tenant": null, "config_version": 1,
                "state": "provisioning", "job_id": "j", "admin_key_id": "k",
                "admin_key": "erk_k_s",
            }),
            json!(OrgProvisioned {
                name: "acme".into(),
                tenant: None,
                config_version: 1,
                state: "provisioning",
                job_id: "j".into(),
                admin_key_id: "k".into(),
                admin_key: "erk_k_s".into(),
            })
        );
        let seeded = json!({ "seeded": false, "reason": "r" });
        assert_eq!(
            json!({ "name": "acme", "starter_model": seeded }),
            json!(OrgCreated {
                name: "acme".into(),
                starter_model: seeded.clone(),
            })
        );
        let detail = crate::pg::DatasetDetail {
            catalog_password: None,
            id: "d1".into(),
            org_id: "o1".into(),
            name: "default".into(),
            display_name: Some("Default".into()),
            entity_type: "person".into(),
            config_path: "/c".into(),
            env: json!({}),
            drop_root: None,
            s3_ingest_bucket: None,
            s3_ingest_prefix: None,
            active_config_version: Some(2),
            state: "active".into(),
            sample: false,
            created_at: "c".into(),
            updated_at: "u".into(),
        };
        assert_eq!(
            json!({
                "name": "default", "display_name": "Default", "entity_type": "person",
                "state": "active", "active_config_version": 2, "sample": false,
                "created_at": "c", "updated_at": "u",
            }),
            json!(DatasetView::from(&detail))
        );
        assert_eq!(
            json!({ "name": "n", "state": "provisioning", "job_id": "j" }),
            json!(DatasetProvisioning {
                name: "n".into(),
                state: "provisioning",
                job_id: "j".into(),
            })
        );
        assert_eq!(
            json!({ "name": "n", "state": "active" }),
            json!(DatasetCreated {
                name: "n".into(),
                state: "active",
            })
        );
    }

    #[test]
    fn resume_and_clear_bodies_are_byte_identical() {
        assert_eq!(
            json!({ "job_id": "j1", "state": "queued" }).to_string(),
            serde_json::to_string(&ResumeAccepted {
                job_id: "j1".into(),
                state: "queued",
            })
            .unwrap()
        );
        let closure = vec!["standardize".to_string(), "match".to_string()];
        assert_eq!(
            json!({
                "cleared": closure,
                "restarting": 1_usize,
                "rotated": 2_usize,
                "reset": 3_usize,
                "reopened": true,
                "demanded_upstream": Vec::<String>::new(),
            })
            .to_string(),
            serde_json::to_string(&ClearAccepted {
                cleared: closure.clone(),
                demanded_upstream: Vec::new(),
                reopened: true,
                reset: 3,
                restarting: 1,
                rotated: 2,
            })
            .unwrap()
        );
    }

    fn value<T: serde::Serialize>(v: &T) -> serde_json::Value {
        serde_json::to_value(v).unwrap()
    }

    #[test]
    fn staged_corrections_carry_the_keys_their_json_did() {
        let ids = vec!["a1".to_string(), "a2".to_string()];
        assert_eq!(
            json!({ "status": "staged", "action_id": "a1", "pending_until_next_reconcile": false }),
            value(&Staged {
                status: "staged",
                action_id: "a1".into(),
                pending_until_next_reconcile: false,
            })
        );
        assert_eq!(
            json!({
                "status": "staged",
                "action_id": "a1",
                "pending_until_next_reconcile": false,
                "apply_job": "j1",
            }),
            value(&StagedApplied {
                status: "staged",
                action_id: "a1".into(),
                pending_until_next_reconcile: false,
                apply_job: "j1".into(),
            })
        );
        // The old body was one object that gained `apply_job` only under
        // `apply_now`; the two structs are its two observable forms.
        let mut old = json!({ "status": "staged", "action_ids": ids });
        assert_eq!(
            old,
            value(&StagedBatch {
                status: "staged",
                action_ids: ids.clone(),
            })
        );
        old["apply_job"] = json!("j1");
        assert_eq!(
            old,
            value(&StagedBatchApplied {
                status: "staged",
                action_ids: ids.clone(),
                apply_job: "j1".into(),
            })
        );
        assert_eq!(
            json!({
                "status": "staged",
                "pairs": 2_usize,
                "action_ids": ids,
                "pending_until_next_reconcile": true,
            }),
            value(&UnmergeStaged {
                status: "staged",
                pairs: 2,
                action_ids: ids.clone(),
                pending_until_next_reconcile: true,
            })
        );
        assert_eq!(
            json!({ "status": "applied", "pairs": 2_usize, "action_ids": ids, "apply_job": "j1" }),
            value(&UnmergeApplied {
                status: "applied",
                pairs: 2,
                action_ids: ids.clone(),
                apply_job: "j1".into(),
            })
        );
    }

    #[test]
    fn labelling_and_merge_group_envelopes_keep_their_shape() {
        let now = chrono::Utc::now();
        let label = |verdict: &str, origin: &str| er_entities::pair_label::PairLabel {
            id: "l".into(),
            org_id: "o".into(),
            dataset_id: "d".into(),
            rec_a_key: "a".into(),
            rec_b_key: "b".into(),
            verdict: verdict.into(),
            origin: origin.into(),
            labeled_by: "u".into(),
            model_version: None,
            score_at_label: Some(0.5),
            note: None,
            created_at: now,
            updated_at: now,
        };
        let labels = [
            label("match", "human"),
            label("no_match", "reviewer"),
            label("no_match", "llm"),
            label("match", "human"),
        ];
        assert_eq!(
            label_coverage(&labels),
            LabelCoverage {
                total: 4,
                matches: 2,
                non_matches: 2,
                by_origin: LabelOrigins {
                    human: 2,
                    reviewer: 1,
                    llm: 1,
                },
            }
        );
        assert_eq!(
            json!({
                "total": 4, "matches": 2, "non_matches": 2,
                "by_origin": { "human": 2, "reviewer": 1, "llm": 1 },
            }),
            value(&label_coverage(&labels))
        );
        assert_eq!(
            json!({ "min": 0.2, "max": 1.0 }),
            value(&LabelBand { min: 0.2, max: 1.0 })
        );
        // The entity has no Serialize difference from its wire form.
        for l in &labels {
            assert_eq!(
                json!(l),
                value(&er_entities::pair_label::PairLabelWire::from(l))
            );
        }
        let items = vec![json!({ "record_key": "k", "entity_id": null })];
        assert_eq!(
            json!({ "items": items, "total": 3_usize, "snapshot": 7 }),
            value(&ReviewMergeGroup {
                items: items.clone(),
                total: 3,
                snapshot: 7,
            })
        );
    }

    #[test]
    fn record_actions_and_deliveries_keep_their_keys() {
        let ids = vec!["a1".to_string(), "a2".to_string()];
        let mut old = json!({
            "status": "staged",
            "action_id": ids.first(),
            "action_ids": ids,
            "count": 2_usize,
            "pending_until_next_reconcile": false,
        });
        assert_eq!(
            old,
            value(&StagedRecords {
                status: "staged",
                action_id: ids.first().cloned(),
                action_ids: ids.clone(),
                count: 2,
                pending_until_next_reconcile: false,
            })
        );
        old["apply_job"] = json!("j1");
        assert_eq!(
            old,
            value(&StagedRecordsApplied {
                status: "staged",
                action_id: ids.first().cloned(),
                action_ids: ids.clone(),
                count: 2,
                pending_until_next_reconcile: false,
                apply_job: "j1".into(),
            })
        );
        // An empty batch never reaches here (422), but its `action_id` is null.
        assert_eq!(
            value(&StagedRecords {
                status: "staged",
                action_id: None,
                action_ids: Vec::new(),
                count: 0,
                pending_until_next_reconcile: false,
            })["action_id"],
            json!(Vec::<String>::new().first())
        );
        assert_eq!(
            json!({
                "status": "staged", "entity_id": "e1", "pairs": 2_usize,
                "action_ids": ids, "pending_until_next_reconcile": true,
            }),
            value(&UnmatchStaged {
                status: "staged",
                entity_id: "e1".into(),
                pairs: 2,
                action_ids: ids.clone(),
                pending_until_next_reconcile: true,
            })
        );
        assert_eq!(
            json!({
                "status": "applied", "entity_id": "e1", "pairs": 2_usize,
                "action_ids": ids, "apply_job": "j1",
            }),
            value(&UnmatchApplied {
                status: "applied",
                entity_id: "e1".into(),
                pairs: 2,
                action_ids: ids.clone(),
                apply_job: "j1".into(),
            })
        );
        let job = job();
        assert_eq!(
            json!({ "delivery_id": "d1", "job": job }),
            value(&DeliveryAccepted {
                delivery_id: "d1".into(),
                job: JobWire::from(&job),
            })
        );
        assert_eq!(
            json!({ "deleted": "l1" }),
            value(&EntityLinkDeleted {
                deleted: "l1".into()
            })
        );
        let items = vec![json!({ "record_key": "k" })];
        assert_eq!(
            json!({ "items": items, "snapshot": 4 }),
            value(&RecordsByKey {
                items: items.clone(),
                snapshot: 4,
            })
        );
    }

    #[test]
    fn config_and_lexicon_bodies_keep_their_keys() {
        let detail = pg::ConfigVersionDetail {
            version: 3,
            yaml: "entity_type: person\n".into(),
            config_hash: "h".into(),
            state: "published".into(),
            tier: Some("rematch".into()),
            created_by: "u".into(),
            created_at: "2026-11-24T00:00:00Z".into(),
            published_at: None,
        };
        // The previous `config_detail_json`.
        assert_eq!(
            json!({
                "version": detail.version, "yaml": detail.yaml,
                "config_hash": detail.config_hash, "state": detail.state,
                "tier": detail.tier, "created_by": detail.created_by,
                "created_at": detail.created_at, "published_at": detail.published_at,
            }),
            value(&ConfigVersionView::from(&detail))
        );
        let row = pg::ConfigVersionRow {
            version: 2,
            config_hash: "g".into(),
            state: "superseded".into(),
            tier: None,
            created_by: "u".into(),
            created_at: "2026-11-23T00:00:00Z".into(),
            published_at: Some("2026-11-23T01:00:00Z".into()),
        };
        assert_eq!(
            json!({
                "version": row.version, "config_hash": row.config_hash, "state": row.state,
                "tier": row.tier, "created_by": row.created_by, "created_at": row.created_at,
                "published_at": row.published_at,
            }),
            value(&ConfigVersionItem::from(&row))
        );
        assert_eq!(
            json!({ "org": "o", "version": 4, "config_hash": "h", "state": "draft" }),
            value(&ConfigDraftCreated {
                org: "o".into(),
                version: 4,
                config_hash: "h".into(),
                state: "draft",
            })
        );
        let tier: Option<&str> = Some("rebuild");
        assert_eq!(
            json!({
                "org": "o", "version": 4, "tier": tier,
                "changed_blocks": ["blocking"], "jobs_enqueued": ["j1", "j2"],
                "published_by": "u", "advisories": [],
            }),
            value(&ConfigPublished {
                org: "o".into(),
                version: 4,
                tier: tier.map(str::to_string),
                changed_blocks: vec!["blocking".into()],
                jobs_enqueued: vec!["j1".into(), "j2".into()],
                published_by: "u".into(),
                advisories: Vec::new(),
            })
        );
        let pairs = vec![("bob".to_string(), "robert".to_string())];
        let old_pairs = json!([{ "variant_a": "bob", "variant_b": "robert" }]);
        assert_eq!(
            json!({ "pairs": old_pairs }),
            value(&Lexicon {
                pairs: lexicon_pairs(&pairs),
            })
        );
        assert_eq!(
            json!({ "pairs": old_pairs, "apply_job": "j9" }),
            value(&LexiconSaved {
                pairs: lexicon_pairs(&pairs),
                apply_job: "j9".into(),
            })
        );
    }

    /// #1648: the schedules list serves a schedule's params through an
    /// allowlist per kind. Every schedulable kind must have a row, so adding a
    /// kind is a decision about what its params may show, not a silent `{}`.
    #[test]
    fn every_schedulable_kind_declares_which_params_it_serves() {
        let declared: Vec<&str> = SCHEDULE_PARAM_KEYS.iter().map(|(k, _)| *k).collect();
        let mut sorted_declared = declared.clone();
        sorted_declared.sort_unstable();
        let mut schedulable = SCHEDULABLE_KINDS.to_vec();
        schedulable.sort_unstable();
        assert_eq!(sorted_declared, schedulable);
        // No served key may be credential-shaped. `connection_id` is the
        // one id-of-a-secret-holder, and it is the point of the field.
        for (kind, keys) in SCHEDULE_PARAM_KEYS {
            for key in keys {
                let lower = key.to_ascii_lowercase();
                for needle in ["secret", "token", "password", "credential", "api_key"] {
                    assert!(!lower.contains(needle), "{kind} serves `{key}`");
                }
            }
        }
    }

    #[test]
    fn schedule_params_keep_only_what_the_kind_reads() {
        let stored = json!({
            "subject": "golden", "tier": 2, "access_token": "x", "note": "y",
        });
        assert_eq!(
            json!({ "subject": "golden", "tier": 2 }),
            schedule_params_view("profile", &stored)
        );
        // A kind that reads nothing serves nothing, whatever was stored.
        assert_eq!(json!({}), schedule_params_view("lake_maintain", &stored));
        // An unknown kind and a non-object document both answer `{}`.
        assert_eq!(json!({}), schedule_params_view("retired_kind", &stored));
        assert_eq!(json!({}), schedule_params_view("extract", &json!("oops")));
        // A pull keeps every key its parser reads, including the optional ones.
        let pull = json!({
            "connection_id": "c", "object": "Lead", "source": "crm", "mode": "full",
            "where": "Industry = 'Retail'", "exclude_converted_leads": false,
            "password": "hunter2",
        });
        let mut expected = pull.clone();
        expected.as_object_mut().unwrap().remove("password");
        assert_eq!(expected, schedule_params_view("extract", &pull));
    }

    #[test]
    fn keys_schedules_and_webhooks_keep_their_keys() {
        assert_eq!(
            json!({ "id": "k1", "key": "er_live_x", "role": "admin" }),
            value(&KeyIssued {
                id: "k1".into(),
                key: "er_live_x".into(),
                role: "admin",
            })
        );
        assert_eq!(
            json!({ "revoked": true }),
            value(&KeyRevoked { revoked: true })
        );
        assert_eq!(
            json!({ "deleted": false }),
            value(&Deleted { deleted: false })
        );
        let row = super::pg::ScheduleRow {
            id: "s1".into(),
            kind: "extract".into(),
            cron: "0 * * * *".into(),
            enabled: true,
            source: "api".into(),
            last_enqueued_at: None,
            params: json!({
                "connection_id": "c1", "object": "Account", "source": "crm",
                "mode": "incremental", "client_secret": "never-served",
            }),
        };
        assert_eq!(
            json!({
                "id": row.id, "kind": row.kind, "cron": row.cron, "enabled": row.enabled,
                "source": row.source, "last_enqueued_at": row.last_enqueued_at,
                "params": {
                    "connection_id": "c1", "object": "Account", "source": "crm",
                    "mode": "incremental",
                },
            }),
            value(&ScheduleItem::from(&row))
        );
        assert_eq!(
            json!({ "id": "s1", "kind": "run_all", "cron": "0 * * * *" }),
            value(&ScheduleCreated {
                id: "s1".into(),
                kind: "run_all".into(),
                cron: "0 * * * *".into(),
            })
        );
        assert_eq!(
            json!({ "id": "s1", "enabled": false }),
            value(&ScheduleToggled {
                id: "s1".into(),
                enabled: false,
            })
        );
        let now = chrono::Utc::now();
        let hook = er_entities::webhook::WebhookWire {
            id: "w1".into(),
            org_id: "o".into(),
            dataset_id: None,
            url: "https://example.test/hook".into(),
            events: json!(["job.succeeded"]),
            active: true,
            created_at: now,
            updated_at: now,
        };
        let names = std::collections::HashMap::from([("ds1".to_string(), "people".to_string())]);
        assert_eq!(
            json!({
                "id": hook.id, "url": hook.url, "events": hook.events, "active": hook.active,
                "dataset": null,
            }),
            value(&WebhookItem::from_wire(&hook, &names))
        );
        let scoped = er_entities::webhook::WebhookWire {
            dataset_id: Some("ds1".into()),
            ..hook.clone()
        };
        assert_eq!(
            value(&WebhookItem::from_wire(&scoped, &names))["dataset"],
            "people",
            "the scope is listed by the dataset's name, the handle its paths take"
        );
        let events = vec!["job.succeeded".to_string()];
        assert_eq!(
            json!({
                "id": "w1", "url": "https://example.test/hook", "events": json!(events),
                "secret": "s", "active": true, "dataset": "people",
            }),
            value(&WebhookCreated {
                id: "w1".into(),
                url: "https://example.test/hook".into(),
                events,
                secret: "s".into(),
                active: true,
                dataset: Some("people".into()),
            })
        );
        assert_eq!(
            json!({ "events": webhook::catalog_json() }),
            value(&WebhookEventCatalog {
                events: webhook::EVENT_CATALOG
                    .iter()
                    .map(|(event, description)| WebhookEventItem { event, description })
                    .collect(),
            })
        );
    }

    #[test]
    fn tag_bodies_keep_their_keys() {
        let now = chrono::Utc::now();
        let tag = er_entities::tag::Tag {
            id: "t1".into(),
            org_id: "o".into(),
            name: "vip".into(),
            description: None,
            kind: "label".into(),
            apply_min_role: Some("steward".into()),
            active: true,
            created_by: "u".into(),
            created_at: now,
            updated_at: now,
        };
        let tagging = er_entities::tagging::Tagging {
            id: "g1".into(),
            org_id: "o".into(),
            dataset_id: "d".into(),
            tag_id: "t1".into(),
            subject_type: "entity".into(),
            subject_id: "e1".into(),
            created_by: "u".into(),
            created_at: now,
            updated_at: now,
        };
        assert_eq!(json!(tag), value(&er_entities::tag::TagWire::from(&tag)));
        let tags = vec![tag];
        assert_eq!(
            json!({ "tags": tags }),
            value(&TagList {
                tags: tags.iter().map(er_entities::tag::TagWire::from).collect(),
            })
        );
        let rows = vec![tagging];
        let wires = || {
            rows.iter()
                .map(er_entities::tagging::TaggingWire::from)
                .collect()
        };
        assert_eq!(
            json!({ "subjects": rows }),
            value(&TagSubjects { subjects: wires() })
        );
        assert_eq!(
            json!({ "taggings": rows, "truncated": true }),
            value(&TaggingList {
                taggings: wires(),
                truncated: true,
            })
        );
        assert_eq!(
            json!({ "applied": true }),
            value(&TagApplied { applied: true })
        );
        assert_eq!(
            json!({ "removed": true }),
            value(&TagRemoved { removed: true })
        );
        assert_eq!(
            json!({ "retired": true }),
            value(&TagRetired { retired: true })
        );
        assert_eq!(
            json!({ "pending_count": 3 }),
            value(&StagedCount { pending_count: 3 })
        );
    }

    #[test]
    fn contradictions_keep_their_keys() {
        let c = er_reconcile::assertions::Contradiction {
            rec_a_key: "a".into(),
            rec_b_key: "c".into(),
            never_assertion_id: "n1".into(),
            always_assertion_ids: vec!["x1".into(), "x2".into()],
            component: ["c".to_string(), "a".to_string(), "b".to_string()].into(),
        };
        let old = json!({
            "contradictions": [{
                "rec_a_key": c.rec_a_key,
                "rec_b_key": c.rec_b_key,
                "never_assertion_id": c.never_assertion_id,
                "always_assertion_ids": c.always_assertion_ids,
                "component": c.component.iter().cloned().collect::<Vec<_>>(),
            }],
        });
        assert_eq!(
            old,
            value(&ContradictionList {
                contradictions: vec![ContradictionItem::from(c)],
            })
        );
    }

    #[test]
    fn the_last_seventeen_keep_their_keys() {
        let now = chrono::Utc::now();
        let m = er_entities::matching_model::MatchingModel {
            id: "m1".into(),
            org_id: "o".into(),
            dataset_id: "d".into(),
            name: "default".into(),
            version: 3,
            entity_type: "person".into(),
            model_json: "not json".into(),
            model_hash: "h".into(),
            model_version_label: "v0003".into(),
            tf_snapshot_id: None,
            state: "active".into(),
            provenance: json!({"origin": "compiled"}),
            created_by: "u".into(),
            activated_at: Some(now),
            created_at: now,
            updated_at: now,
        };
        // The previous `model_summary` json!, with the unparseable document's
        // null algorithm version.
        assert_eq!(
            json!({
                "id": m.id, "name": m.name, "version": m.version,
                "entity_type": m.entity_type, "model_hash": m.model_hash,
                "model_version_label": m.model_version_label,
                "comparator_algorithm_version": null, "tf_snapshot_id": m.tf_snapshot_id,
                "state": m.state, "provenance": m.provenance, "created_by": m.created_by,
                "activated_at": m.activated_at.as_ref().map(super::pg::ts),
                "created_at": super::pg::ts(&m.created_at),
            }),
            value(&model_summary(&m))
        );
        assert_eq!(value(&ModelSummary::from(&m)), value(&model_summary(&m)));
        assert_eq!(json!({}), value(&EmailAccepted {}));
        let conn = super::pg::SalesforceConnectionRow {
            id: "c1".into(),
            name: "prod".into(),
            instance_url: "https://x.my.salesforce.com".into(),
            auth_kind: "client_credentials".into(),
            api_version: "v62.0".into(),
            active: true,
        };
        assert_eq!(
            json!({
                "id": conn.id, "name": conn.name, "instance_url": conn.instance_url,
                "auth_kind": conn.auth_kind, "api_version": conn.api_version, "active": conn.active,
            }),
            value(&SalesforceConnectionItem::from(&conn))
        );
        let pair = er_cli::PreviewPair {
            rec_a_key: "a".into(),
            rec_b_key: "b".into(),
            match_probability: 0.9,
            evidence: "{\"mw_email\": 2.0}".into(),
        };
        assert_eq!(
            json!({
                "rec_a_key": "a", "rec_b_key": "b", "match_probability": 0.9,
                "confidence": dedupe_core::confidence::Confidence::from_probability(0.9).display(),
                "evidence": {"mw_email": 2.0},
            }),
            value(&PreviewPairView::from(&pair))
        );
        let audit = super::pg::AuditEntry {
            id: 7,
            at: "2026-11-24T00:00:00.000000Z".into(),
            actor: "u".into(),
            org: Some("o".into()),
            dataset: None,
            action: "label.record".into(),
            detail: json!({"n": 1}),
            trace_id: None,
        };
        assert_eq!(
            json!({
                "id": 7, "at": audit.at, "actor": "u", "org": "o", "dataset": null,
                "action": "label.record", "detail": {"n": 1}, "trace_id": null,
            }),
            value(&audit)
        );
        // The attempt bodies serialize each task through its wire, which
        // leaves out the attempt's `token_hash` and nothing else.
        let task: er_entities::task_instance::TaskInstance = serde_json::from_str(
            r#"{
            "id": "t1", "org_id": "o", "dataset_id": "d", "job_id": "j", "task_id": "match",
            "seq": 1, "try_number": 1, "live": true, "archived_reason": null, "kind": "pod",
            "state": "failed", "trigger_rule": "all_succeeded", "upstream": [], "teardown": false,
            "segment": null, "resource_class": null, "next_resource_class": null,
            "escalated_from": null, "max_tries": 3, "launches": 1, "max_launches": 3,
            "not_before": null, "input": null, "output": null, "outcome": null,
            "exit_code": 1, "termination_reason": null, "error_class": "data",
            "error_detail": "boom", "owner_epoch": null, "k8s_job_name": null,
            "pod_name": null, "pod_uid": "p", "node_name": null, "image_digest": null,
            "snapshot_start": null, "snapshot_end": null, "counters": null,
            "trace_context": null, "token_hash": "secret-hash", "scheduled_at": null,
            "queued_at": null, "started_at": null, "heartbeat_at": null,
            "finished_at": null, "created_at": "2026-11-24T00:00:00Z",
            "updated_at": "2026-11-24T00:00:00Z"
        }"#,
        )
        .unwrap();
        let mut old = json!(task);
        old.as_object_mut().unwrap().remove("token_hash");
        let wire = er_entities::task_instance::TaskInstanceWire::from(&task);
        assert_eq!(old, value(&wire));
        assert_eq!(
            json!({ "archived": old, "retry": null }),
            value(&AttemptRetried {
                archived: wire,
                retry: None,
            })
        );
    }
}

#[cfg(test)]
mod query_param_tests {
    //! #865: the named query structs keep the `HashMap` bag's behaviour on every
    //! boundary a caller can reach, except one stated change: a repeated key.
    use super::*;
    use axum::extract::Query;

    fn parse<T: serde::de::DeserializeOwned>(query: &str) -> Result<T, String> {
        let uri: axum::http::Uri = format!("/x?{query}").parse().unwrap();
        Query::<T>::try_from_uri(&uri)
            .map(|Query(q)| q)
            .map_err(|e| e.to_string())
    }

    macro_rules! boundaries {
        ($($ty:ident),* $(,)?) => {$(
            // Missing: no parameter is required (each was a `HashMap` lookup).
            parse::<$ty>("").unwrap_or_else(|e| panic!("{}: empty query: {e}", stringify!($ty)));
            // Unknown: ignored, as the bag ignored keys nobody read.
            parse::<$ty>("definitely_not_a_param=1")
                .unwrap_or_else(|e| panic!("{}: unknown key: {e}", stringify!($ty)));
        )*};
    }

    #[test]
    fn every_query_struct_accepts_missing_and_unknown_parameters() {
        boundaries!(
            ModelVersionEvaluationQuery,
            ListJobsQuery,
            JobsGlobalQuery,
            AuditGlobalQuery,
            AuditIndexQuery,
            GoldenRecordsListQuery,
            OrgDataQualityQuery,
            DuplicatesListQuery,
            InsightSourcesQuery,
            InsightsQuery,
            QualityQuery,
            DatasetProfileQuery,
            MatchScoresListQuery,
            LabelingNextQuery,
            LabelsListQuery,
            MatchPreviewQuery,
            BlockingEstimateQuery,
            ReviewsListQuery,
            AssertionsListQuery,
            UploadImportQuery,
            ImportsListQuery,
            ImportsRecentQuery,
            RunEntityEventsQuery,
            MergePlansQuery,
            TagsIndexQuery,
            TagSubjectsQuery,
            TaggingsIndexQuery,
        );
    }

    #[test]
    fn values_arrive_as_the_bag_delivered_them() {
        // Present-but-empty stays `Some("")`, so `parse_limit("")` and friends
        // see exactly what they saw from the bag; text is not trimmed here.
        let q: ReviewsListQuery = parse("limit=&cursor=abc&status=%20open%20").unwrap();
        assert_eq!(q.limit.as_deref(), Some(""));
        assert_eq!(q.cursor.as_deref(), Some("abc"));
        assert_eq!(q.status.as_deref(), Some(" open "));
        // A non-numeric number is still the handler's to ignore, not a 400.
        let q: DuplicatesListQuery = parse("min_members=lots&limit=-3").unwrap();
        assert_eq!(q.min_members.as_deref(), Some("lots"));
        assert_eq!(q.limit.as_deref(), Some("-3"));
    }

    #[test]
    fn a_repeated_key_is_now_refused_where_the_bag_kept_the_last() {
        // The one behaviour change: `HashMap` kept the last of `?tag=a&tag=b`
        // silently; a struct field refuses the duplicate (axum answers 400).
        let bag: std::collections::HashMap<String, String> =
            parse("tag=a&tag=b").expect("the bag kept a value");
        assert_eq!(bag.get("tag").map(String::as_str), Some("b"));
        let err = parse::<DuplicatesListQuery>("tag=a&tag=b").unwrap_err();
        assert!(err.contains("duplicate field"), "{err}");
    }
}
