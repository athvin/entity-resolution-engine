//! Tenant auto-provisioning: what `POST /v1/orgs` does when given only a name.
//!
//! This existed in the Python control plane and was never ported, which is why
//! `create_org`'s auto branch answered a flat 503 and why six `ERSERVER_*`
//! template variables in `scripts/frontend-dev/env.sh` were read by nothing. The whole
//! contract around it survived the port intact, though — the `orgs.state` enum
//! still declares `provisioning`, `publish_config_version` still refuses a
//! provisioning org, the BFF still posts `{name}` to `/api/admin/orgs` and polls
//! a progress panel, the registry still has a `provision_job_id` column, and the
//! Playwright mock still implements the full flow. Only the server was missing.
//!
//! **Two modes, because the lake lives in different places.** A dev stack keeps
//! its DuckLake as a catalog file beside a data directory (what every `lake_e2e`
//! case uses, and what `frontend/dev/` now runs); AWS keeps the catalog in
//! Postgres and the data in S3. Provisioning has to be able to produce either,
//! so the target is a declared profile rather than a hardcoded assumption.
//!
//! **Unconfigured stays a 503.** With no `ER_PROVISION_MODE` the auto branch
//! behaves exactly as before, which is what keeps `pg_orgs`'s "the faithful 503"
//! assertion meaningful: it now tests the *unconfigured* path rather than an
//! unimplemented one.
//!
//! **One starter config per entity type (#1721).** A workspace resolves people
//! or accounts, fixed for its life, and the founder chooses which at sign-up.
//! The profile therefore names a starter per type, and provisioning copies the
//! one asked for. The person starter is required; the account one is optional,
//! and a profile without it refuses an account request by naming the variable
//! rather than handing over the person starter — which is how a founder who
//! chose accounts used to end up with a person workspace.

use std::path::{Path, PathBuf};

use er_config::EntityType;
use serde_json::{Map, Value, json};

/// The person starter config. Read first: the unsuffixed
/// [`TEMPLATE_FALLBACK_VAR`] is its fallback.
pub const TEMPLATE_PERSON_VAR: &str = "ER_PROVISION_CONFIG_TEMPLATE_PERSON";
/// The single starter every profile named before #1721, still read as the
/// person starter when [`TEMPLATE_PERSON_VAR`] is unset, so a deployment
/// configured before the split provisions exactly as it did.
pub const TEMPLATE_FALLBACK_VAR: &str = "ER_PROVISION_CONFIG_TEMPLATE";
/// The account starter config. Optional.
pub const TEMPLATE_ACCOUNT_VAR: &str = "ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT";

/// The account workspace's engine settings, merged over the shared
/// `ER_PROVISION_ENV_JSON` for an account org or dataset (#1731).
pub const ENV_ACCOUNT_VAR: &str = "ER_PROVISION_ENV_JSON_ACCOUNT";

/// The env keys that describe ONE corpus's engine artifacts: the model a run
/// falls back to with no active registry version, its term frequencies, and
/// the dictionaries trained on that kind of record. A person corpus's are
/// meaningless for accounts, so the shared env's are never carried into an
/// account workspace (#1731). Only [`ENV_ACCOUNT_VAR`] supplies them there.
/// Without it, an account run with no trained model refuses on the missing
/// key rather than scoring companies with the person model.
pub const ENGINE_CORPUS_KEYS: [&str; 6] = [
    "ER_MODEL_PATH",
    "ER_MODEL_VERSION",
    "ER_TF_PATH",
    "ER_TF_SNAPSHOT_ID",
    "ER_LEXICON_PATH",
    "ER_IGNORE_WORDS_PATH",
];

/// The variable naming `entity_type`'s starter — what a refusal tells the
/// operator to set.
#[must_use]
pub fn template_var(entity_type: EntityType) -> &'static str {
    match entity_type {
        EntityType::Person => TEMPLATE_PERSON_VAR,
        EntityType::Account => TEMPLATE_ACCOUNT_VAR,
    }
}

/// `person` | `account`: the two models a workspace can be provisioned as,
/// by their wire names. `None` for anything else, which the API answers 422.
#[must_use]
pub fn parse_entity_type(raw: &str) -> Option<EntityType> {
    match raw {
        "person" => Some(EntityType::Person),
        "account" => Some(EntityType::Account),
        _ => None,
    }
}

/// The wire name of `entity_type`, as `datasets.entity_type` stores it.
#[must_use]
pub fn entity_type_name(entity_type: EntityType) -> &'static str {
    match entity_type {
        EntityType::Person => "person",
        EntityType::Account => "account",
    }
}

/// Where a provisioned tenant's lake is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A DuckLake catalog FILE plus a data directory under the profile root.
    /// Single-writer by nature, which suits one dispatcher per tenant.
    Local,
    /// A per-tenant Postgres database for the catalog (`er_t_<org>`, the naming
    /// the retired compose file documented) plus an object-store data prefix.
    Postgres,
}

impl Mode {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local" => Some(Self::Local),
            "postgres" => Some(Self::Postgres),
            _ => None,
        }
    }
}

/// The operator-declared provisioning target.
#[derive(Debug, Clone)]
pub struct Profile {
    pub mode: Mode,
    /// Root for per-tenant directories: the lake (local mode), the config file
    /// and the drop directory (both modes).
    pub root: PathBuf,
    /// The PERSON starter config, copied in as a person workspace's version 1
    /// — and so the starter of every request that names no entity type, which
    /// is every request made before #1721.
    ///
    /// Required rather than embedded. A config this server invented would be a
    /// guess at the tenant's schema that still had to satisfy
    /// `config_reference_problems`, and getting it wrong would strand a tenant
    /// with a config they cannot run. The operator states it.
    pub config_template: PathBuf,
    /// The ACCOUNT starter config (#1721). `None` provisions people only: an
    /// account request is then refused with [`TEMPLATE_ACCOUNT_VAR`] named,
    /// never handed the person starter.
    pub account_config_template: Option<PathBuf>,
    /// `postgres` mode: the maintenance DSN used to `CREATE DATABASE`.
    pub maint_dsn: Option<String>,
    /// `postgres` mode: the data-path template, `{org}` substituted
    /// (e.g. `s3://lake/{org}/`).
    pub data_template: Option<String>,
    /// Extra per-tenant env merged into every provisioned org — S3 credentials,
    /// DuckDB knobs, anything the engine needs that is environment rather than
    /// tenant. Declared values never override the paths derived below. Its
    /// [`ENGINE_CORPUS_KEYS`] are the PERSON engine's: an account workspace
    /// does not get them.
    pub env_extra: Map<String, Value>,
    /// `ER_PROVISION_ENV_JSON_ACCOUNT`: merged over [`Profile::env_extra`] for
    /// an account workspace, and the only source of its
    /// [`ENGINE_CORPUS_KEYS`]. Empty when unset.
    pub account_env_extra: Map<String, Value>,
}

/// Why a profile could not be built. Each is an operator misconfiguration, so
/// each says which variable is wrong rather than just "invalid".
#[derive(Debug, PartialEq, Eq)]
pub enum ProfileError {
    UnknownMode(String),
    Missing(&'static str),
    BadEnvJson(String),
    BadAccountEnvJson(String),
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownMode(got) => {
                write!(
                    f,
                    "ER_PROVISION_MODE must be 'local' or 'postgres', got {got:?}"
                )
            }
            Self::Missing(key) => write!(f, "{key} is required when ER_PROVISION_MODE is set"),
            Self::BadEnvJson(e) => write!(f, "ER_PROVISION_ENV_JSON is not a JSON object: {e}"),
            Self::BadAccountEnvJson(e) => {
                write!(f, "{ENV_ACCOUNT_VAR} is not a JSON object: {e}")
            }
        }
    }
}

impl Profile {
    /// Read the profile from the environment. `Ok(None)` means provisioning is
    /// deliberately off — the auto branch keeps answering 503 — while `Err`
    /// means it was switched on and configured wrongly, which is worth saying
    /// out loud rather than silently treating as off.
    pub fn from_env() -> Result<Option<Self>, ProfileError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// [`Profile::from_env`] over any variable source — the seam that makes
    /// the parsing testable, since a test cannot `set_var` (it is `unsafe`
    /// under edition 2024 and the workspace denies `unsafe_code`).
    ///
    /// # Errors
    /// [`ProfileError`] naming the variable that is wrong, when provisioning is
    /// switched on and misconfigured.
    pub fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<Self>, ProfileError> {
        let set = |key: &str| lookup(key).filter(|v| !v.trim().is_empty());
        let Some(raw) = set("ER_PROVISION_MODE") else {
            return Ok(None);
        };
        let mode = Mode::parse(&raw).ok_or_else(|| ProfileError::UnknownMode(raw.clone()))?;
        let required = |key: &'static str| -> Result<String, ProfileError> {
            set(key).ok_or(ProfileError::Missing(key))
        };
        let config_template = set(TEMPLATE_PERSON_VAR)
            .or_else(|| set(TEMPLATE_FALLBACK_VAR))
            .ok_or(ProfileError::Missing(
                "ER_PROVISION_CONFIG_TEMPLATE_PERSON (or ER_PROVISION_CONFIG_TEMPLATE)",
            ))?;
        let env_object = |raw: Option<String>| -> Result<Map<String, Value>, String> {
            match raw.as_deref() {
                None | Some("") => Ok(Map::new()),
                Some(raw) => match serde_json::from_str::<Value>(raw) {
                    Ok(Value::Object(map)) => Ok(map),
                    Ok(other) => Err(format!("expected an object, got {}", kind_of(&other))),
                    Err(e) => Err(e.to_string()),
                },
            }
        };
        let env_extra =
            env_object(lookup("ER_PROVISION_ENV_JSON")).map_err(ProfileError::BadEnvJson)?;
        let account_env_extra =
            env_object(lookup(ENV_ACCOUNT_VAR)).map_err(ProfileError::BadAccountEnvJson)?;
        Ok(Some(Self {
            mode,
            root: PathBuf::from(required("ER_PROVISION_ROOT")?),
            config_template: PathBuf::from(config_template),
            account_config_template: set(TEMPLATE_ACCOUNT_VAR).map(PathBuf::from),
            maint_dsn: match mode {
                Mode::Postgres => Some(required("ER_PROVISION_MAINT_DSN")?),
                Mode::Local => None,
            },
            data_template: match mode {
                Mode::Postgres => Some(required("ER_PROVISION_DATA_TEMPLATE")?),
                Mode::Local => None,
            },
            env_extra,
            account_env_extra,
        }))
    }

    /// The starter config a workspace of `entity_type` is provisioned from, or
    /// `None` when this profile names none for that type.
    #[must_use]
    pub fn config_template_for(&self, entity_type: EntityType) -> Option<&Path> {
        match entity_type {
            EntityType::Person => Some(&self.config_template),
            EntityType::Account => self.account_config_template.as_deref(),
        }
    }

    /// The paths and env a tenant will get. PURE — no filesystem, no database —
    /// so `create_org` can answer with the plan while the `provision` job does
    /// the slow work, and so the derivation is testable without a lake.
    #[must_use]
    pub fn plan(&self, org: &str) -> Plan {
        let dir = self.root.join(org);
        let config_path = dir.join("config.yaml");
        let drop_root = dir.join("drop");
        let (catalog, data_path, tenant) = match self.mode {
            Mode::Local => (
                path_string(&dir.join("lake").join("catalog.ducklake")),
                path_string(&dir.join("lake").join("data")),
                None,
            ),
            Mode::Postgres => {
                let database = tenant_database(org);
                (
                    // DuckLake's Postgres catalog DSN, pointed at the tenant's
                    // own database on the same server as the maintenance DSN.
                    catalog_dsn(self.maint_dsn.as_deref().unwrap_or_default(), &database),
                    self.data_template
                        .as_deref()
                        .unwrap_or_default()
                        .replace("{org}", org),
                    Some(database),
                )
            }
        };

        // Derived paths win over `env_extra`: an operator template that also set
        // ER_LAKE_CATALOG would otherwise silently point every tenant at one
        // lake, which is a tenant-isolation failure rather than a typo.
        let mut env: Map<String, Value> = self.env_extra.clone();
        for (key, value) in [
            ("ER_CONFIG_PATH", path_string(&config_path)),
            ("ER_LAKE_CATALOG", catalog),
            ("ER_LAKE_DATA_PATH", data_path),
        ] {
            env.insert(key.to_string(), json!(value));
        }

        Plan {
            org: org.to_string(),
            dir,
            config_path,
            drop_root,
            tenant,
            env,
        }
    }

    /// [`Profile::plan`] for a workspace of `entity_type`: the same paths, and
    /// the env with that type's engine settings (#1731). A person workspace
    /// gets the shared env as it always did. An account workspace gets it
    /// without the shared [`ENGINE_CORPUS_KEYS`], with
    /// [`Profile::account_env_extra`] merged over it. The derived keys still
    /// win.
    #[must_use]
    pub fn plan_as(&self, org: &str, entity_type: EntityType) -> Plan {
        let mut plan = self.plan(org);
        plan.env = self.typed_env(plan.env, entity_type, org, None);
        plan
    }

    /// [`Profile::plan_dataset`] for a dataset of `entity_type`; see
    /// [`Profile::plan_as`].
    #[must_use]
    pub fn plan_dataset_as(&self, org: &str, dataset: &str, entity_type: EntityType) -> Plan {
        let mut plan = self.plan_dataset(org, dataset);
        plan.env = self.typed_env(plan.env, entity_type, org, Some(dataset));
        plan
    }

    fn typed_env(
        &self,
        mut env: Map<String, Value>,
        entity_type: EntityType,
        org: &str,
        dataset: Option<&str>,
    ) -> Map<String, Value> {
        if entity_type == EntityType::Person {
            return env;
        }
        // The derived keys, kept aside so an overlay that names one cannot
        // repoint the workspace (the isolation rule `plan` states).
        let derived: Vec<(String, Value)> = [
            "ER_CONFIG_PATH",
            "ER_LAKE_CATALOG",
            "ER_LAKE_DATA_PATH",
            "ER_LAKE_CATALOG_SCHEMA",
        ]
        .iter()
        .filter_map(|k| env.get(*k).map(|v| ((*k).to_string(), v.clone())))
        .collect();
        for key in ENGINE_CORPUS_KEYS {
            env.remove(key);
        }
        for (key, value) in &self.account_env_extra {
            let value = match (value.as_str(), dataset) {
                (Some(text), Some(dataset)) => {
                    json!(text.replace("{org}", org).replace("{dataset}", dataset))
                }
                _ => value.clone(),
            };
            env.insert(key.clone(), value);
        }
        for (key, value) in derived {
            env.insert(key, value);
        }
        env
    }

    /// The paths and env a DATASET will get — the per-dataset twin of
    /// [`Profile::plan`], equally pure. New datasets nest under the org
    /// directory; the org's original flat layout remains the `default`
    /// dataset's, by the convergence sweep's verbatim copy.
    ///
    /// Postgres mode shares the org's one catalog database and separates
    /// datasets by DuckLake's `METADATA_SCHEMA` (`ER_LAKE_CATALOG_SCHEMA`,
    /// `ds_<dataset>`); the data path substitutes `{dataset}` when the
    /// template declares it and otherwise nests `<dataset>/` under the org's
    /// substituted path. Local mode gives each dataset its own catalog file —
    /// the file is the isolation, so no schema option is set.
    #[must_use]
    pub fn plan_dataset(&self, org: &str, dataset: &str) -> Plan {
        let dir = self.root.join(org).join(dataset);
        let config_path = dir.join("config.yaml");
        let drop_root = dir.join("drop");
        let (catalog, data_path, tenant, catalog_schema) = match self.mode {
            Mode::Local => (
                path_string(&dir.join("lake").join("catalog.ducklake")),
                path_string(&dir.join("lake").join("data")),
                None,
                None,
            ),
            Mode::Postgres => {
                let database = tenant_database(org);
                let template = self.data_template.as_deref().unwrap_or_default();
                let data = if template.contains("{dataset}") {
                    template.replace("{org}", org).replace("{dataset}", dataset)
                } else {
                    format!(
                        "{}/{dataset}",
                        template.replace("{org}", org).trim_end_matches('/')
                    )
                };
                (
                    catalog_dsn(self.maint_dsn.as_deref().unwrap_or_default(), &database),
                    data,
                    Some(database),
                    Some(dataset_schema(dataset)),
                )
            }
        };

        // env_extra values may carry {org}/{dataset} so per-dataset artifact
        // paths (ER_TF_PATH, ER_MODEL_PATH, ER_LEXICON_PATH) need declaring
        // once. Derived keys still win, for the same isolation reason as
        // `plan`'s.
        let mut env: Map<String, Value> = self
            .env_extra
            .iter()
            .map(|(k, v)| {
                let v = match v.as_str() {
                    Some(text) => json!(text.replace("{org}", org).replace("{dataset}", dataset)),
                    None => v.clone(),
                };
                (k.clone(), v)
            })
            .collect();
        for (key, value) in [
            ("ER_CONFIG_PATH", path_string(&config_path)),
            ("ER_LAKE_CATALOG", catalog),
            ("ER_LAKE_DATA_PATH", data_path),
        ] {
            env.insert(key.to_string(), json!(value));
        }
        if let Some(schema) = catalog_schema {
            env.insert("ER_LAKE_CATALOG_SCHEMA".to_string(), json!(schema));
        }

        Plan {
            org: org.to_string(),
            dir,
            config_path,
            drop_root,
            tenant,
            env,
        }
    }
}

/// `ds_<dataset>`, folded like [`tenant_database`]: the DuckLake
/// `METADATA_SCHEMA` holding one dataset's catalog tables inside the org's
/// shared metadata database.
#[must_use]
pub fn dataset_schema(dataset: &str) -> String {
    let safe: String = dataset
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("ds_{safe}")
}

/// What provisioning one tenant will create.
#[derive(Debug, Clone)]
pub struct Plan {
    pub org: String,
    pub dir: PathBuf,
    pub config_path: PathBuf,
    pub drop_root: PathBuf,
    /// `postgres` mode: the catalog database to create. `None` in local mode,
    /// and the field the API reports as `tenant`.
    pub tenant: Option<String>,
    pub env: Map<String, Value>,
}

impl Plan {
    /// The org env as the `orgs.env` jsonb column.
    #[must_use]
    pub fn env_json(&self) -> Value {
        Value::Object(self.env.clone())
    }
}

/// `er_t_<org>`, with anything not legal in an unquoted identifier folded to
/// `_`. The naming the retired dev compose documented ("tenant databases
/// (er_t_*) are created here by provisioning").
#[must_use]
pub fn tenant_database(org: &str) -> String {
    let safe: String = org
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("er_t_{safe}")
}

/// What DuckLake's `ATTACH 'ducklake:<metadata>'` needs in front of a libpq
/// connection string to choose its Postgres catalog. Without it the string is
/// opened as a FILE PATH: `Cannot open file "postgresql://…"` (#1796).
pub const POSTGRES_CATALOG_PREFIX: &str = "postgres:";

/// The tenant's lake catalog, derived from the ONE maintenance DSN: that DSN
/// re-pointed at the tenant's database, in the form DuckLake attaches
/// (`postgres:` + the libpq connection string).
///
/// Everything else the maintenance DSN carries rides along — host, port,
/// credentials, and its query, so `sslmode=verify-full&sslrootcert=…` (the
/// production posture, infrastructure.md §8) holds the catalog connection to
/// the same TLS as the maintenance one. libpq reads both parameters natively.
/// The maintenance DSN itself is left exactly as the operator wrote it: it is
/// what `CREATE DATABASE` connects with, through tokio-postgres, which refuses
/// the prefix.
#[must_use]
fn catalog_dsn(maint: &str, database: &str) -> String {
    format!("{POSTGRES_CATALOG_PREFIX}{}", repoint_dsn(maint, database))
}

/// The plain DSN inside a lake catalog string, for a client that connects to
/// the catalog database itself rather than attaching it (tokio-postgres, e.g.
/// a dataset purge's `DROP SCHEMA`): the `ducklake:` and `postgres:` prefixes
/// DuckLake needs are removed, and a string without them is returned as is.
#[must_use]
pub fn catalog_connection_dsn(catalog: &str) -> &str {
    let rest = catalog.strip_prefix("ducklake:").unwrap_or(catalog);
    rest.strip_prefix(POSTGRES_CATALOG_PREFIX).unwrap_or(rest)
}

/// Re-point a Postgres DSN at another database, keeping host, credentials and
/// options. Both libpq forms are served: a `postgresql://` URI (what a deployed
/// profile uses, since `er-pg-tls` reads `sslmode`/`sslrootcert` from its
/// query) and the keyword form (`host=… dbname=…`, what the test tier uses).
#[must_use]
fn repoint_dsn(maint: &str, database: &str) -> String {
    if !(maint.starts_with("postgresql://") || maint.starts_with("postgres://")) {
        // Keyword form: a repeated keyword's LAST value wins, in libpq and in
        // tokio-postgres alike, so appending re-points it without re-tokenizing
        // values that may be quoted.
        return format!("{} dbname={database}", maint.trim_end());
    }
    // Split off any query string, replace the last path segment, reassemble.
    let (base, query) = match maint.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (maint, None),
    };
    let trimmed = base.trim_end_matches('/');
    let replaced = match trimmed.rfind('/') {
        // Only treat the tail as a database name when it is not part of the
        // scheme (`postgresql://host` has its last '/' inside the scheme).
        Some(idx) if !trimmed[..idx].ends_with(':') && !trimmed[..idx].ends_with('/') => {
            format!("{}/{database}", &trimmed[..idx])
        }
        _ => format!("{trimmed}/{database}"),
    };
    match query {
        Some(q) => format!("{replaced}?{q}"),
        None => replaced,
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// Create the tenant's directories and starter config. Idempotent: a retried
/// `provision` job must not fail because the first attempt got this far.
///
/// # Errors
/// Returns the IO failure, named with the path it was trying to create.
pub fn create_workspace(plan: &Plan, template: &Path) -> Result<(), String> {
    for dir in [&plan.dir, &plan.drop_root] {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    let yaml = std::fs::read_to_string(template)
        .map_err(|e| format!("read starter config {}: {e}", template.display()))?;
    // Only write the config when absent, so a retry cannot clobber a config the
    // tenant has since published over.
    if !plan.config_path.exists() {
        std::fs::write(&plan.config_path, yaml)
            .map_err(|e| format!("write {}: {e}", plan.config_path.display()))?;
    }
    Ok(())
}

/// The starter config's text, for recording as the tenant's config version 1.
///
/// # Errors
/// Returns the read failure.
pub fn starter_config(template: &Path) -> Result<String, String> {
    std::fs::read_to_string(template)
        .map_err(|e| format!("read starter config {}: {e}", template.display()))
}

/// Create the local DuckLake: the lake directory and its data subdirectory. The
/// catalog FILE is created by DuckDB on first attach, so this only has to make
/// the places it will live. Idempotent.
///
/// # Errors
/// Returns the IO failure.
pub fn create_local_lake(plan: &Plan) -> Result<(), String> {
    let catalog = plan
        .env
        .get("ER_LAKE_CATALOG")
        .and_then(Value::as_str)
        .ok_or("plan is missing ER_LAKE_CATALOG")?;
    let data = plan
        .env
        .get("ER_LAKE_DATA_PATH")
        .and_then(Value::as_str)
        .ok_or("plan is missing ER_LAKE_DATA_PATH")?;
    if let Some(parent) = Path::new(catalog).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    std::fs::create_dir_all(data).map_err(|e| format!("create {data}: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(mode: Mode) -> Profile {
        Profile {
            mode,
            root: PathBuf::from("/srv/tenants"),
            config_template: PathBuf::from("/srv/starter.yaml"),
            account_config_template: None,
            maint_dsn: Some("postgresql://postgres:pw@catalog:5432/ducklake".to_string()),
            data_template: Some("s3://lake/{org}/".to_string()),
            env_extra: Map::new(),
            account_env_extra: Map::new(),
        }
    }

    #[test]
    fn a_local_plan_puts_the_lake_under_the_tenants_own_directory() {
        let plan = profile(Mode::Local).plan("acme");
        assert_eq!(
            plan.env["ER_CONFIG_PATH"],
            json!("/srv/tenants/acme/config.yaml")
        );
        assert_eq!(
            plan.env["ER_LAKE_CATALOG"],
            json!("/srv/tenants/acme/lake/catalog.ducklake")
        );
        assert_eq!(
            plan.env["ER_LAKE_DATA_PATH"],
            json!("/srv/tenants/acme/lake/data")
        );
        assert_eq!(plan.drop_root, PathBuf::from("/srv/tenants/acme/drop"));
        // No catalog database in local mode; the API reports no `tenant`.
        assert!(plan.tenant.is_none());
    }

    #[test]
    fn a_postgres_plan_gets_its_own_catalog_database_and_data_prefix() {
        let plan = profile(Mode::Postgres).plan("acme");
        assert_eq!(plan.tenant.as_deref(), Some("er_t_acme"));
        // The catalog DSN keeps host and credentials and swaps only the database,
        // so a tenant cannot end up sharing the maintenance database.
        // In the form DuckLake attaches: `postgres:` + the libpq DSN (#1796).
        assert_eq!(
            plan.env["ER_LAKE_CATALOG"],
            json!("postgres:postgresql://postgres:pw@catalog:5432/er_t_acme")
        );
        assert_eq!(plan.env["ER_LAKE_DATA_PATH"], json!("s3://lake/acme/"));
    }

    /// Two tenants must never share a lake. This is the assertion that would
    /// catch a template substitution silently dropping `{org}`.
    #[test]
    fn two_tenants_never_share_a_catalog_or_a_data_path() {
        for mode in [Mode::Local, Mode::Postgres] {
            let a = profile(mode).plan("alpha");
            let b = profile(mode).plan("beta");
            assert_ne!(
                a.env["ER_LAKE_CATALOG"], b.env["ER_LAKE_CATALOG"],
                "{mode:?}"
            );
            assert_ne!(
                a.env["ER_LAKE_DATA_PATH"], b.env["ER_LAKE_DATA_PATH"],
                "{mode:?}"
            );
            assert_ne!(a.config_path, b.config_path, "{mode:?}");
            assert_ne!(a.drop_root, b.drop_root, "{mode:?}");
        }
    }

    /// An operator template that also names a lake must not win. Letting it
    /// through would point every tenant at one catalog — a tenant-isolation
    /// failure dressed as a configuration typo.
    #[test]
    fn declared_env_cannot_override_the_derived_lake_paths() {
        let mut p = profile(Mode::Local);
        p.env_extra = serde_json::from_str(
            r#"{"ER_LAKE_CATALOG":"/shared/everyones.ducklake",
                "ER_LAKE_DATA_PATH":"/shared/data",
                "ER_CONFIG_PATH":"/shared/config.yaml",
                "ER_DUCKDB_THREADS":"4"}"#,
        )
        .unwrap();
        let plan = p.plan("acme");
        assert_eq!(
            plan.env["ER_LAKE_CATALOG"],
            json!("/srv/tenants/acme/lake/catalog.ducklake")
        );
        assert_eq!(
            plan.env["ER_LAKE_DATA_PATH"],
            json!("/srv/tenants/acme/lake/data")
        );
        assert_eq!(
            plan.env["ER_CONFIG_PATH"],
            json!("/srv/tenants/acme/config.yaml")
        );
        // Everything else the operator declared is kept.
        assert_eq!(plan.env["ER_DUCKDB_THREADS"], json!("4"));
    }

    /// The variables a profile is read from, as a lookup over a fixed map.
    fn from_vars(vars: &[(&str, &str)]) -> Result<Option<Profile>, ProfileError> {
        let vars: std::collections::HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        Profile::from_lookup(|key| vars.get(key).cloned())
    }

    const LOCAL: [(&str, &str); 2] = [
        ("ER_PROVISION_MODE", "local"),
        ("ER_PROVISION_ROOT", "/srv/tenants"),
    ];

    /// A deployment configured before #1721 named one starter. It must keep
    /// provisioning people exactly as it did, and provision no accounts.
    #[test]
    fn the_unsuffixed_template_is_still_the_person_starter() {
        let mut vars = LOCAL.to_vec();
        vars.push(("ER_PROVISION_CONFIG_TEMPLATE", "/srv/starter.yaml"));
        let p = from_vars(&vars).unwrap().unwrap();
        assert_eq!(
            p.config_template_for(EntityType::Person),
            Some(Path::new("/srv/starter.yaml"))
        );
        assert_eq!(p.config_template_for(EntityType::Account), None);
    }

    #[test]
    fn each_entity_type_reads_its_own_starter() {
        let mut vars = LOCAL.to_vec();
        vars.extend([
            ("ER_PROVISION_CONFIG_TEMPLATE", "/srv/old.yaml"),
            ("ER_PROVISION_CONFIG_TEMPLATE_PERSON", "/srv/person.yaml"),
            ("ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT", "/srv/account.yaml"),
        ]);
        let p = from_vars(&vars).unwrap().unwrap();
        // The specific name wins over the fallback.
        assert_eq!(
            p.config_template_for(EntityType::Person),
            Some(Path::new("/srv/person.yaml"))
        );
        assert_eq!(
            p.config_template_for(EntityType::Account),
            Some(Path::new("/srv/account.yaml"))
        );
    }

    /// An account starter alone is not a profile: every request that names no
    /// type is a person request, and it would have nothing to copy.
    #[test]
    fn a_profile_without_a_person_starter_names_both_variables() {
        let mut vars = LOCAL.to_vec();
        vars.push(("ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT", "/srv/account.yaml"));
        let err = from_vars(&vars).unwrap_err();
        let said = err.to_string();
        assert!(
            said.contains("ER_PROVISION_CONFIG_TEMPLATE_PERSON")
                && said.contains("ER_PROVISION_CONFIG_TEMPLATE)"),
            "{said}"
        );
    }

    #[test]
    fn blank_variables_count_as_unset() {
        assert!(from_vars(&[("ER_PROVISION_MODE", "  ")]).unwrap().is_none());
        let mut vars = LOCAL.to_vec();
        vars.extend([
            ("ER_PROVISION_CONFIG_TEMPLATE_PERSON", ""),
            ("ER_PROVISION_CONFIG_TEMPLATE", "/srv/starter.yaml"),
            ("ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT", " "),
        ]);
        let p = from_vars(&vars).unwrap().unwrap();
        assert_eq!(p.config_template, PathBuf::from("/srv/starter.yaml"));
        assert!(p.account_config_template.is_none());
    }

    #[test]
    fn only_the_two_supported_models_parse() {
        for t in [EntityType::Person, EntityType::Account] {
            assert_eq!(parse_entity_type(entity_type_name(t)), Some(t));
        }
        for raw in ["", "Person", "organisation", "accounts"] {
            assert_eq!(parse_entity_type(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn a_tenant_database_name_is_a_legal_identifier() {
        assert_eq!(tenant_database("acme"), "er_t_acme");
        assert_eq!(tenant_database("ACME-Corp"), "er_t_acme_corp");
        assert_eq!(tenant_database("a.b c"), "er_t_a_b_c");
    }

    #[test]
    fn a_catalog_dsn_swaps_only_the_database() {
        assert_eq!(
            catalog_dsn("postgresql://u:p@h:5432/ducklake", "er_t_x"),
            "postgres:postgresql://u:p@h:5432/er_t_x"
        );
        // A trailing slash is not a database name.
        assert_eq!(
            catalog_dsn("postgresql://u:p@h:5432/", "er_t_x"),
            "postgres:postgresql://u:p@h:5432/er_t_x"
        );
        // No database at all: append rather than eat the host.
        assert_eq!(
            catalog_dsn("postgresql://u:p@h:5432", "er_t_x"),
            "postgres:postgresql://u:p@h:5432/er_t_x"
        );
        // Query parameters (sslmode and friends) survive.
        assert_eq!(
            catalog_dsn("postgresql://u:p@h/ducklake?sslmode=require", "er_t_x"),
            "postgres:postgresql://u:p@h/er_t_x?sslmode=require"
        );
    }

    /// #1796: the catalog is what DuckLake ATTACHes, and DuckLake opens
    /// anything without the `postgres:` prefix as a file path — which is how a
    /// Postgres-mode tenant's provision job failed every time.
    #[test]
    fn a_postgres_catalog_is_in_the_form_ducklake_attaches() {
        let catalog = catalog_dsn("postgres://u:p@h:5432/maint", "er_t_x");
        assert!(catalog.starts_with(POSTGRES_CATALOG_PREFIX), "{catalog}");
        assert_eq!(catalog, "postgres:postgres://u:p@h:5432/er_t_x");
    }

    /// Prod Aurora requires `verify-full` against the RDS bundle
    /// (infrastructure.md §8). The catalog connection must carry the same
    /// parameters the maintenance one does, or the tenant's lake would connect
    /// with less verification than the control plane.
    #[test]
    fn a_catalog_dsn_carries_the_maintenance_dsns_tls_parameters() {
        let maint = "postgresql://er_provision:pw@aurora.example:5432/postgres\
                     ?sslmode=verify-full&sslrootcert=/etc/ssl/rds/global-bundle.pem";
        assert_eq!(
            catalog_dsn(maint, "er_t_acme"),
            "postgres:postgresql://er_provision:pw@aurora.example:5432/er_t_acme\
             ?sslmode=verify-full&sslrootcert=/etc/ssl/rds/global-bundle.pem"
        );
    }

    /// The keyword form re-points by appending `dbname=`, and both clients
    /// that read the result take a repeated keyword's last value. Proven
    /// against tokio-postgres's own parser, which is what a purge connects with.
    #[test]
    fn a_keyword_maintenance_dsn_is_repointed_too() {
        let maint = "host=pg port=5432 user=er password=er dbname=postgres sslmode=disable";
        let catalog = catalog_dsn(maint, "er_t_x");
        assert_eq!(
            catalog,
            "postgres:host=pg port=5432 user=er password=er dbname=postgres sslmode=disable \
             dbname=er_t_x"
        );
        let parsed: tokio_postgres::Config = catalog_connection_dsn(&catalog).parse().unwrap();
        assert_eq!(parsed.get_dbname(), Some("er_t_x"));
        assert_eq!(parsed.get_user(), Some("er"));
    }

    #[test]
    fn a_catalog_connection_dsn_strips_only_ducklakes_prefixes() {
        let uri = "postgresql://u:p@h/er_t_x?sslmode=require";
        assert_eq!(catalog_connection_dsn(&format!("postgres:{uri}")), uri);
        assert_eq!(
            catalog_connection_dsn(&format!("ducklake:postgres:{uri}")),
            uri
        );
        assert_eq!(
            catalog_connection_dsn("postgres:host=pg dbname=lake"),
            "host=pg dbname=lake"
        );
        // A bare DSN (an org written before #1796) and a file catalog pass
        // through untouched.
        assert_eq!(catalog_connection_dsn(uri), uri);
        assert_eq!(
            catalog_connection_dsn("/srv/er/lake/catalog.ducklake"),
            "/srv/er/lake/catalog.ducklake"
        );
    }
}
