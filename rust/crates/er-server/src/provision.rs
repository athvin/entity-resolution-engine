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
//!
//! **Each org gets its own copy of the engine files (#1827).** `train` appends
//! the tenant's term frequencies — derived from its records — to the file its
//! `ER_TF_PATH` names, and puts the trained model under `ER_MODELS_ROOT`. A
//! profile pointing those at one shared path stores every tenant's TF rows in
//! one file. With [`ENGINE_SEED_VAR`] set, provisioning copies the base files
//! into the org's own [`ENGINE_DIR`] (`<root>/<org>/_engine/`) without ever
//! replacing one, and the profile's env names them there through `{org}`.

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

/// The directory of base engine files — model, TF, dictionaries — that each
/// new org gets its own copy of (#1827). Optional: unset, provisioning copies
/// nothing and the env's engine paths are used as written.
pub const ENGINE_SEED_VAR: &str = "ER_PROVISION_ENGINE_SEED_DIR";

/// The org's engine directory under `<root>/<org>/`: where [`ENGINE_SEED_VAR`]
/// is copied to. Underscored because a dataset name must start with a letter
/// or digit, so no dataset's own directory (`<root>/<org>/<dataset>/`) can be
/// this one — purging a dataset removes its directory.
pub const ENGINE_DIR: &str = "_engine";

/// The dataset an org's own env belongs to: the convergence sweep copies the
/// org's env verbatim into its `default` dataset, so that is what `{dataset}`
/// means in an org plan.
const DEFAULT_DATASET: &str = "default";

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
    /// [`ENGINE_SEED_VAR`]: copied into each org's [`ENGINE_DIR`]. `None`
    /// provisions exactly as before.
    pub engine_seed_dir: Option<PathBuf>,
}

/// Why a profile could not be built. Each is an operator misconfiguration, so
/// each says which variable is wrong rather than just "invalid".
#[derive(Debug, PartialEq, Eq)]
pub enum ProfileError {
    UnknownMode(String),
    Missing(&'static str),
    /// `ER_PROVISION_MAINT_DSN` is not a `postgresql://` URI (#1815): each
    /// tenant's catalog DSN is derived from it by URI surgery — the tenant's
    /// own role in the userinfo, the tenant's database in the path, the
    /// query (TLS) kept — and a keyword DSN has no structure to do that on.
    MaintDsnNotUri,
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
            Self::MaintDsnNotUri => write!(
                f,
                "ER_PROVISION_MAINT_DSN must be a postgresql:// URI in postgres mode: each \
                 tenant's catalog DSN is derived from it"
            ),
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
                Mode::Postgres => {
                    let maint = required("ER_PROVISION_MAINT_DSN")?;
                    if !is_postgres_uri(&maint) {
                        return Err(ProfileError::MaintDsnNotUri);
                    }
                    Some(maint)
                }
                Mode::Local => None,
            },
            data_template: match mode {
                Mode::Postgres => Some(required("ER_PROVISION_DATA_TEMPLATE")?),
                Mode::Local => None,
            },
            env_extra,
            account_env_extra,
            engine_seed_dir: set(ENGINE_SEED_VAR).map(PathBuf::from),
        }))
    }

    /// Where `org`'s engine files are seeded, when this profile seeds them.
    fn engine_seed(&self, org: &str) -> Option<EngineSeed> {
        self.engine_seed_dir.as_ref().map(|from| EngineSeed {
            from: from.clone(),
            into: self.root.join(org).join(ENGINE_DIR),
        })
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
        //
        // `{org}` is substituted here as in `plan_dataset` (#1827): the org's
        // env is the one its default dataset copies, so an engine path
        // declared once as `<root>/{org}/_engine/…` names this org's copy.
        // Before, only a dataset plan substituted, and an org kept the
        // placeholder literally.
        let mut env = templated(&self.env_extra, org, DEFAULT_DATASET);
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
            engine_seed: self.engine_seed(org),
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
        plan.env = self.typed_env(plan.env, entity_type, org, DEFAULT_DATASET);
        plan
    }

    /// [`Profile::plan_dataset`] for a dataset of `entity_type`; see
    /// [`Profile::plan_as`].
    #[must_use]
    pub fn plan_dataset_as(&self, org: &str, dataset: &str, entity_type: EntityType) -> Plan {
        let mut plan = self.plan_dataset(org, dataset);
        plan.env = self.typed_env(plan.env, entity_type, org, dataset);
        plan
    }

    fn typed_env(
        &self,
        mut env: Map<String, Value>,
        entity_type: EntityType,
        org: &str,
        dataset: &str,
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
        // Substituted for an org plan too (#1827), not only a dataset's.
        env.extend(templated(&self.account_env_extra, org, dataset));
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
        let mut env = templated(&self.env_extra, org, dataset);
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
            // The ORG's engine directory, not one per dataset: the dataset's
            // env names it through `{org}`, and seeding again here fills in a
            // file the org's own provisioning predates.
            engine_seed: self.engine_seed(org),
        }
    }
}

/// `env` with `{org}` and `{dataset}` substituted in every string value.
fn templated(env: &Map<String, Value>, org: &str, dataset: &str) -> Map<String, Value> {
    env.iter()
        .map(|(key, value)| {
            let value = match value.as_str() {
                Some(text) => json!(text.replace("{org}", org).replace("{dataset}", dataset)),
                None => value.clone(),
            };
            (key.clone(), value)
        })
        .collect()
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
    /// The org's engine files to seed, when the profile names a seed directory.
    pub engine_seed: Option<EngineSeed>,
}

/// One org's copy of the profile's base engine files (#1827).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineSeed {
    /// [`ENGINE_SEED_VAR`]: the files every org starts from.
    pub from: PathBuf,
    /// `<root>/<org>/`[`ENGINE_DIR`]: the org's own copies, which its runs
    /// read and its training appends to.
    pub into: PathBuf,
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

fn is_postgres_uri(dsn: &str) -> bool {
    dsn.starts_with("postgresql://") || dsn.starts_with("postgres://")
}

/// A `postgresql://` URI taken apart just far enough for the surgery
/// provisioning needs: `scheme://[userinfo@]host[:port][/path][?query]`.
/// Hand-rolled rather than a URL library, because every transform here is a
/// whole-component swap and the components are kept verbatim — host, port and
/// query are never re-encoded, so what the operator wrote is what libpq reads.
struct PgUri<'a> {
    scheme: &'a str,
    userinfo: Option<&'a str>,
    hostport: &'a str,
    query: Option<&'a str>,
}

impl<'a> PgUri<'a> {
    fn parse(dsn: &'a str) -> Option<Self> {
        let scheme = ["postgresql://", "postgres://"]
            .into_iter()
            .find(|s| dsn.starts_with(s))?;
        let rest = &dsn[scheme.len()..];
        let (rest, query) = match rest.split_once('?') {
            Some((r, q)) => (r, Some(q)),
            None => (rest, None),
        };
        let authority = rest.split_once('/').map_or(rest, |(a, _)| a);
        // The LAST '@' ends the userinfo: a percent-encoded password has none,
        // but splitting from the right is the RFC 3986 reading regardless.
        let (userinfo, hostport) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };
        (!hostport.is_empty()).then_some(Self {
            scheme,
            userinfo,
            hostport,
            query,
        })
    }

    fn user(&self) -> Option<&'a str> {
        let user = self
            .userinfo?
            .split_once(':')
            .map_or(self.userinfo?, |(u, _)| u);
        (!user.is_empty()).then_some(user)
    }

    fn password(&self) -> Option<&'a str> {
        let (_, password) = self.userinfo?.split_once(':')?;
        (!password.is_empty()).then_some(password)
    }

    /// Reassemble with the given userinfo and database. `userinfo` is used as
    /// written, so a caller passes only `[a-z0-9_]` roles and hex passwords,
    /// which need no percent-encoding.
    fn build(&self, userinfo: Option<&str>, database: &str) -> String {
        let mut out = String::from(self.scheme);
        if let Some(userinfo) = userinfo {
            out.push_str(userinfo);
            out.push('@');
        }
        out.push_str(self.hostport);
        out.push('/');
        out.push_str(database);
        if let Some(query) = self.query {
            out.push('?');
            out.push_str(query);
        }
        out
    }

    fn database(&self, dsn: &'a str) -> &'a str {
        let rest = &dsn[self.scheme.len()..];
        let rest = rest.split_once('?').map_or(rest, |(r, _)| r);
        rest.split_once('/').map_or("", |(_, path)| path)
    }
}

/// The tenant's lake catalog as the org and dataset envs hold it: the
/// maintenance DSN re-pointed at the tenant's database AND at the tenant's own
/// role (#1815), with NO password, in the form DuckLake attaches (`postgres:`
/// + the libpq URI).
///
/// The role is the database's namesake, `er_t_<org>`, and reaches that one
/// database only (`dispatcher::create_tenant_catalog`). Before #1815 the
/// catalog carried the maintenance credentials themselves, so every tenant's
/// task pods held a login that could create databases and open every other
/// tenant's catalog.
///
/// The query rides along — `sslmode=verify-full&sslrootcert=…`, the production
/// posture (infrastructure.md §8) — so the catalog connection is held to the
/// maintenance connection's TLS. The password is not here: an env is
/// credential-free (pg.rs `credential_key_shape`), and the tenant's password
/// lives in `tenant_catalog_roles`, merged in memory by
/// [`with_catalog_password`] when a lake is opened.
#[must_use]
fn catalog_dsn(maint: &str, database: &str) -> String {
    match PgUri::parse(maint) {
        Some(uri) => format!(
            "{POSTGRES_CATALOG_PREFIX}{}",
            uri.build(Some(database), database)
        ),
        // `Profile::from_lookup` refuses a non-URI maintenance DSN, so this is
        // a profile built by hand; keep it visibly wrong rather than guessing.
        None => format!("{POSTGRES_CATALOG_PREFIX}{maint}"),
    }
}

/// The maintenance DSN re-pointed at another database, credentials and query
/// kept: how provisioning reaches into a tenant's new database to grant its
/// role the `public` schema.
#[must_use]
pub fn maintenance_dsn_for(maint: &str, database: &str) -> String {
    PgUri::parse(maint).map_or_else(
        || maint.to_string(),
        |uri| uri.build(uri.userinfo, database),
    )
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

/// The login role a `postgres:` URI catalog names, when it names one.
#[must_use]
pub fn catalog_role(catalog: &str) -> Option<String> {
    PgUri::parse(catalog_connection_dsn(catalog))?
        .user()
        .map(str::to_string)
}

/// A catalog with the tenant role's password merged in, IN MEMORY: what a lake
/// is opened with. Never write the result back to an env, a job's params or a
/// log line (#1815). A catalog that is not a `postgres:` URI naming a role is
/// returned as is.
#[must_use]
pub fn with_catalog_password(catalog: &str, password: &str) -> String {
    let dsn = catalog_connection_dsn(catalog);
    match PgUri::parse(dsn) {
        Some(uri) if uri.user().is_some() => {
            let user = uri.user().unwrap_or_default();
            format!(
                "{POSTGRES_CATALOG_PREFIX}{}",
                uri.build(Some(&format!("{user}:{password}")), uri.database(dsn))
            )
        }
        _ => catalog.to_string(),
    }
}

/// An env with [`with_catalog_password`] applied to its `ER_LAKE_CATALOG`, or
/// a copy of it unchanged when there is no password to merge.
#[must_use]
pub fn lake_env_with_password(env: &Value, password: Option<&str>) -> Value {
    let mut env = env.clone();
    if let (Some(password), Some(map)) = (password, env.as_object_mut())
        && let Some(catalog) = map.get("ER_LAKE_CATALOG").and_then(Value::as_str)
    {
        let merged = with_catalog_password(catalog, password);
        map.insert("ER_LAKE_CATALOG".to_string(), Value::String(merged));
    }
    env
}

/// `text` with the catalog's password, if it carries one, replaced by `***`:
/// for an error raised while opening a lake. DuckDB's attach error quotes the
/// whole connection string it was given — measured: `Unable to connect to
/// Postgres at "postgresql://er_t_…:<password>@…"` — so every lake opener
/// passes its error through this before it reaches a job's error_detail or a
/// log line.
#[must_use]
pub fn redact_catalog_password(text: &str, catalog: &str) -> String {
    match PgUri::parse(catalog_connection_dsn(catalog)).and_then(|uri| uri.password()) {
        Some(password) => text.replace(password, "***"),
        None => text.to_string(),
    }
}

/// A new catalog-role password: 32 random bytes, hex. Hex so it needs no
/// quoting in `ALTER ROLE … PASSWORD '…'` and no percent-encoding in a URI.
#[must_use]
pub fn new_role_password() -> String {
    use rand::Rng;
    let mut buf = [0u8; 32];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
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

/// Create the tenant's directories, starter config and, when the profile seeds
/// them, its engine files. Idempotent: a retried `provision` job must not fail
/// because the first attempt got this far.
///
/// # Errors
/// Returns the IO failure, named with the path it was trying to create.
pub fn create_workspace(plan: &Plan, template: &Path) -> Result<(), String> {
    prepare_workspace(plan)?;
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

/// Prepare the paths and shared engine files for provisioning.
pub(crate) fn prepare_workspace(plan: &Plan) -> Result<(), String> {
    for dir in [&plan.dir, &plan.drop_root] {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    if let Some(seed) = &plan.engine_seed {
        seed_engine(seed)?;
    }
    Ok(())
}

/// Copy every regular file in `seed.from` into `seed.into` that is not already
/// there (#1827).
///
/// **Never replaces a file.** The org's TF file is where `train` appends the
/// org's snapshots, so a provisioning retry, a dataset's provisioning or a
/// later profile change re-running this must leave it as it is. A file the
/// seed gains later is still filled in. Each copy is written to a scratch file
/// beside its target and moved into place only if the name is still free
/// ([`tempfile::NamedTempFile::persist_noclobber`]), so a crash mid-copy leaves
/// no truncated file for the next attempt to mistake for a seeded one, and two
/// provisioners racing cannot overwrite each other.
///
/// Dot-files are skipped, and links are followed: a `ConfigMap` or `Secret`
/// mount presents each key as a link into its `..data` directory. A copy is
/// owner-only (`0600`, the scratch file's mode); the owner is the one uid
/// er-api, the dispatcher and every task pod run as.
///
/// # Errors
/// The IO failure, named with the path involved. An unreadable or missing
/// seed directory is one: an org whose env names engine files that were never
/// copied would fail its first run instead.
pub fn seed_engine(seed: &EngineSeed) -> Result<(), String> {
    std::fs::create_dir_all(&seed.into)
        .map_err(|e| format!("create {}: {e}", seed.into.display()))?;
    let entries = std::fs::read_dir(&seed.from)
        .map_err(|e| format!("read engine seed directory {}: {e}", seed.from.display()))?;
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("read engine seed directory {}: {e}", seed.from.display()))?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let source = entry.path();
        let is_file = std::fs::metadata(&source)
            .map_err(|e| format!("read engine seed {}: {e}", source.display()))?
            .is_file();
        let target = seed.into.join(&name);
        if !is_file || target.exists() {
            continue;
        }
        let mut scratch = tempfile::Builder::new()
            .prefix(".seed-")
            .tempfile_in(&seed.into)
            .map_err(|e| format!("create a scratch file in {}: {e}", seed.into.display()))?;
        let mut reader = std::fs::File::open(&source)
            .map_err(|e| format!("read engine seed {}: {e}", source.display()))?;
        std::io::copy(&mut reader, &mut scratch)
            .map_err(|e| format!("copy {} to {}: {e}", source.display(), target.display()))?;
        match scratch.persist_noclobber(&target) {
            // AlreadyExists: another provisioner seeded it between the check
            // and here. Theirs stands; the scratch file is removed on drop.
            Err(e) if e.error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(format!("seed {}: {}", target.display(), e.error));
            }
            _ => {}
        }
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
            engine_seed_dir: None,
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
        // In the form DuckLake attaches (`postgres:` + the libpq URI, #1796),
        // naming the tenant's own role and no password (#1815).
        assert_eq!(
            plan.env["ER_LAKE_CATALOG"],
            json!("postgres:postgresql://er_t_acme@catalog:5432/er_t_acme")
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
    fn a_catalog_dsn_names_the_tenant_database_and_role_and_no_password() {
        assert_eq!(
            catalog_dsn("postgresql://u:p@h:5432/ducklake", "er_t_x"),
            "postgres:postgresql://er_t_x@h:5432/er_t_x"
        );
        // A trailing slash, or no database at all, is not a database name.
        assert_eq!(
            catalog_dsn("postgresql://u:p@h:5432/", "er_t_x"),
            "postgres:postgresql://er_t_x@h:5432/er_t_x"
        );
        assert_eq!(
            catalog_dsn("postgresql://u:p@h:5432", "er_t_x"),
            "postgres:postgresql://er_t_x@h:5432/er_t_x"
        );
        assert_eq!(
            catalog_dsn("postgres://u:p@h:5432/maint", "er_t_x"),
            "postgres:postgres://er_t_x@h:5432/er_t_x"
        );
    }

    /// Prod Aurora requires `verify-full` against the RDS bundle
    /// (infrastructure.md §8): the catalog connection carries the maintenance
    /// DSN's TLS parameters, while its credentials are the tenant's own.
    #[test]
    fn a_catalog_dsn_carries_the_maintenance_dsns_tls_parameters() {
        let maint = "postgresql://er_provision:pw@aurora.example:5432/postgres\
                     ?sslmode=verify-full&sslrootcert=/etc/ssl/rds/global-bundle.pem";
        assert_eq!(
            catalog_dsn(maint, "er_t_acme"),
            "postgres:postgresql://er_t_acme@aurora.example:5432/er_t_acme\
             ?sslmode=verify-full&sslrootcert=/etc/ssl/rds/global-bundle.pem"
        );
    }

    /// #1815: the provisioner's login must never reach a tenant's env.
    #[test]
    fn no_maintenance_credential_reaches_a_tenants_catalog() {
        let catalog = catalog_dsn("postgresql://er_provision:s3cret@h/postgres", "er_t_acme");
        assert!(!catalog.contains("er_provision"), "{catalog}");
        assert!(!catalog.contains("s3cret"), "{catalog}");
        assert_eq!(catalog_role(&catalog).as_deref(), Some("er_t_acme"));
    }

    #[test]
    fn the_password_is_merged_in_memory_and_redacted_from_errors() {
        let catalog = "postgres:postgresql://er_t_acme@h:5432/er_t_acme?sslmode=require";
        let opened = with_catalog_password(catalog, "abc123");
        assert_eq!(
            opened,
            "postgres:postgresql://er_t_acme:abc123@h:5432/er_t_acme?sslmode=require"
        );
        // tokio-postgres takes it without the prefix.
        let parsed: tokio_postgres::Config = catalog_connection_dsn(&opened).parse().unwrap();
        assert_eq!(parsed.get_user(), Some("er_t_acme"));
        assert_eq!(parsed.get_dbname(), Some("er_t_acme"));
        let error = format!("Unable to connect to Postgres at {opened}: refused");
        let redacted = redact_catalog_password(&error, &opened);
        assert!(!redacted.contains("abc123"), "{redacted}");
        assert!(redacted.contains("er_t_acme:***@"), "{redacted}");
        // A file catalog, or one with no role, is untouched.
        assert_eq!(
            with_catalog_password("/lake/catalog.ducklake", "x"),
            "/lake/catalog.ducklake"
        );
        let env = serde_json::json!({ "ER_LAKE_CATALOG": catalog, "ER_LAKE_DATA_PATH": "/d" });
        let merged = lake_env_with_password(&env, Some("abc123"));
        assert_eq!(merged["ER_LAKE_CATALOG"], json!(opened));
        assert_eq!(merged["ER_LAKE_DATA_PATH"], json!("/d"));
        assert_eq!(lake_env_with_password(&env, None), env);
    }

    #[test]
    fn a_keyword_maintenance_dsn_is_refused_in_postgres_mode() {
        let vars = [
            ("ER_PROVISION_MODE", "postgres"),
            ("ER_PROVISION_ROOT", "/srv/tenants"),
            ("ER_PROVISION_CONFIG_TEMPLATE", "/srv/starter.yaml"),
            ("ER_PROVISION_MAINT_DSN", "host=pg user=er dbname=postgres"),
            ("ER_PROVISION_DATA_TEMPLATE", "/srv/lakes/{org}/"),
        ];
        assert_eq!(from_vars(&vars).unwrap_err(), ProfileError::MaintDsnNotUri);
    }

    #[test]
    fn a_new_role_password_is_64_hex_characters_and_never_repeats() {
        let a = new_role_password();
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, new_role_password());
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

    // ---- per-org engine files (#1827) ------------------------------------

    const SEED_TF: &str = "model_version,tf_snapshot_id,column_name,value,tf_value\n\
                           v0001,SNAP1,first_name,ann,0.5\n";

    /// A root, a seed directory holding a base model, TF and lexicon, and a
    /// starter config, all in one temporary directory.
    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let seed = dir.path().join("seed");
            std::fs::create_dir_all(&seed).unwrap();
            std::fs::write(seed.join("model.json"), "{}").unwrap();
            std::fs::write(seed.join("model.tf.csv"), SEED_TF).unwrap();
            std::fs::write(seed.join("lexicon.csv"), "name,variant\n").unwrap();
            std::fs::write(dir.path().join("starter.yaml"), "version: 1\n").unwrap();
            Self { dir }
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join("tenants")
        }

        fn seed(&self) -> PathBuf {
            self.dir.path().join("seed")
        }

        fn starter(&self) -> PathBuf {
            self.dir.path().join("starter.yaml")
        }

        /// The profile a deployment declares: every engine path, and the
        /// models root, in the org's own engine directory.
        fn profile(&self, seeded: bool) -> Profile {
            let root = self.root().display().to_string();
            let env = format!(
                r#"{{"ER_MODEL_PATH":"{root}/{{org}}/_engine/model.json",
                    "ER_TF_PATH":"{root}/{{org}}/_engine/model.tf.csv",
                    "ER_LEXICON_PATH":"{root}/{{org}}/_engine/lexicon.csv",
                    "ER_MODELS_ROOT":"{root}/{{org}}/_engine/models"}}"#
            );
            let seed = self.seed().display().to_string();
            let starter = self.starter().display().to_string();
            let mut vars = vec![
                ("ER_PROVISION_MODE", "local"),
                ("ER_PROVISION_ROOT", root.as_str()),
                ("ER_PROVISION_CONFIG_TEMPLATE_PERSON", starter.as_str()),
                ("ER_PROVISION_ENV_JSON", env.as_str()),
            ];
            if seeded {
                vars.push((ENGINE_SEED_VAR, seed.as_str()));
            }
            from_vars(&vars).unwrap().unwrap()
        }

        /// Provision `org` the way both provisioners do.
        fn provision(&self, profile: &Profile, org: &str) -> Plan {
            let plan = profile.plan_as(org, EntityType::Person);
            create_workspace(&plan, &self.starter()).unwrap();
            plan
        }
    }

    fn env_path(plan: &Plan, key: &str) -> PathBuf {
        PathBuf::from(plan.env[key].as_str().unwrap())
    }

    /// Every file under `dir`, by its path relative to it, with its bytes.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(&at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    out.push((path.strip_prefix(dir).unwrap().to_path_buf(), bytes));
                }
            }
        }
        out.sort();
        out
    }

    /// The acceptance case: two orgs from one profile get distinct TF files
    /// and models roots, each holding the base snapshot its first run reads.
    #[test]
    fn two_orgs_get_their_own_tf_file_and_models_root() {
        let fx = Fixture::new();
        let profile = fx.profile(true);
        let alpha = fx.provision(&profile, "alpha");
        let beta = fx.provision(&profile, "beta");

        for key in [
            "ER_TF_PATH",
            "ER_MODEL_PATH",
            "ER_LEXICON_PATH",
            "ER_MODELS_ROOT",
        ] {
            assert_ne!(alpha.env[key], beta.env[key], "{key}");
        }
        for plan in [&alpha, &beta] {
            let tf = env_path(plan, "ER_TF_PATH");
            // Inside the org's own directory, so an org purge removes it.
            assert!(tf.starts_with(&plan.dir), "{}", tf.display());
            assert!(
                env_path(plan, "ER_MODELS_ROOT").starts_with(&plan.dir),
                "{:?}",
                plan.env["ER_MODELS_ROOT"]
            );
            assert_eq!(std::fs::read_to_string(&tf).unwrap(), SEED_TF);
            assert!(env_path(plan, "ER_MODEL_PATH").is_file());
            assert!(env_path(plan, "ER_LEXICON_PATH").is_file());
        }
        // A dataset added later reads its org's copy, not a shared one.
        let dataset = profile.plan_dataset_as("alpha", "sales", EntityType::Person);
        assert_eq!(dataset.env["ER_TF_PATH"], alpha.env["ER_TF_PATH"]);
        assert_eq!(dataset.engine_seed, alpha.engine_seed);
    }

    /// `train` appends the org's snapshot to the TF file its env names; the
    /// other org's files, and the seed, must not change by a byte.
    #[test]
    fn a_train_in_one_org_leaves_the_others_files_byte_identical() {
        let fx = Fixture::new();
        let profile = fx.profile(true);
        let alpha = fx.provision(&profile, "alpha");
        let beta = fx.provision(&profile, "beta");
        let beta_before = snapshot(&beta.dir);
        let seed_before = snapshot(&fx.seed());

        let trained = "model_version,tf_snapshot_id,column_name,value,tf_value\n\
                       trained-r1,tf-r1,first_name,zed,0.25\n";
        let alpha_tf = env_path(&alpha, "ER_TF_PATH");
        crate::dispatcher::append_tf_snapshot(&alpha_tf.to_string_lossy(), trained).unwrap();
        // …and lands its model under the org's models root.
        let run_dir = env_path(&alpha, "ER_MODELS_ROOT").join("r1");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::write(run_dir.join("model.json"), "{}").unwrap();

        assert!(
            std::fs::read_to_string(&alpha_tf)
                .unwrap()
                .ends_with("trained-r1,tf-r1,first_name,zed,0.25\n")
        );
        assert_eq!(snapshot(&beta.dir), beta_before);
        assert_eq!(snapshot(&fx.seed()), seed_before);
    }

    /// A retried provision, a dataset's provisioning and the convergence of a
    /// later profile all re-run the seed. None may replace the TF file the
    /// org has trained into; a file the seed gained since is still filled in.
    #[test]
    fn seeding_never_replaces_a_file_already_there() {
        let fx = Fixture::new();
        let profile = fx.profile(true);
        let alpha = fx.provision(&profile, "alpha");
        let tf = env_path(&alpha, "ER_TF_PATH");
        crate::dispatcher::append_tf_snapshot(
            &tf.to_string_lossy(),
            "model_version,tf_snapshot_id,column_name,value,tf_value\n\
             trained-r1,tf-r1,first_name,zed,0.25\n",
        )
        .unwrap();
        let trained = std::fs::read(&tf).unwrap();

        std::fs::write(fx.seed().join("ignore_words.csv"), "word\n").unwrap();
        // Not seeds: a dot-file, and a directory (a ConfigMap mount's `..data`
        // is both).
        std::fs::write(fx.seed().join(".hidden"), "x").unwrap();
        std::fs::create_dir_all(fx.seed().join("..data")).unwrap();
        std::fs::create_dir_all(fx.seed().join("nested")).unwrap();

        fx.provision(&profile, "alpha");
        create_workspace(
            &profile.plan_dataset_as("alpha", "sales", EntityType::Person),
            &fx.starter(),
        )
        .unwrap();

        assert_eq!(std::fs::read(&tf).unwrap(), trained);
        let engine = alpha.engine_seed.as_ref().unwrap().into.clone();
        let mut names: Vec<String> = std::fs::read_dir(&engine)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        // No scratch file left behind, nothing that was not a seed.
        assert_eq!(
            names,
            [
                "ignore_words.csv",
                "lexicon.csv",
                "model.json",
                "model.tf.csv"
            ]
        );
    }

    /// A seed directory that is not there fails provisioning, naming it,
    /// rather than leaving an org whose env names files never copied.
    #[test]
    fn a_missing_seed_directory_fails_provisioning_by_name() {
        let fx = Fixture::new();
        let mut profile = fx.profile(true);
        profile.engine_seed_dir = Some(fx.dir.path().join("absent"));
        let plan = profile.plan_as("alpha", EntityType::Person);
        let err = create_workspace(&plan, &fx.starter()).unwrap_err();
        assert!(err.contains("absent"), "{err}");
    }

    /// Without the variable nothing is copied and no engine directory is
    /// made: a profile that predates #1827 provisions as it did.
    #[test]
    fn a_profile_without_a_seed_directory_seeds_nothing() {
        let fx = Fixture::new();
        let profile = fx.profile(false);
        assert!(profile.engine_seed_dir.is_none());
        let plan = fx.provision(&profile, "alpha");
        assert!(plan.engine_seed.is_none());
        assert!(!plan.dir.join(ENGINE_DIR).exists());
        assert!(plan.config_path.is_file());
    }

    /// An org's env substitutes `{org}` (and `{dataset}`, as its default
    /// dataset's) like a dataset's always did. Before #1827 an org plan kept
    /// the placeholders literally, so no profile could name a per-org file.
    #[test]
    fn an_org_plan_substitutes_the_placeholders_in_the_declared_env() {
        let mut p = profile(Mode::Local);
        p.env_extra = serde_json::from_str(
            r#"{"ER_TF_PATH":"/srv/{org}/tf.csv","ER_X":"{org}/{dataset}","ER_N":2}"#,
        )
        .unwrap();
        p.account_env_extra =
            serde_json::from_str(r#"{"ER_TF_PATH":"/srv/{org}/acct.tf.csv"}"#).unwrap();
        let plan = p.plan("acme");
        assert_eq!(plan.env["ER_TF_PATH"], json!("/srv/acme/tf.csv"));
        assert_eq!(plan.env["ER_X"], json!("acme/default"));
        assert_eq!(plan.env["ER_N"], json!(2));
        let account = p.plan_as("acme", EntityType::Account);
        assert_eq!(account.env["ER_TF_PATH"], json!("/srv/acme/acct.tf.csv"));
        // Values with no placeholder are carried exactly.
        p.env_extra = serde_json::from_str(r#"{"ER_TF_PATH":"/srv/shared/tf.csv"}"#).unwrap();
        assert_eq!(
            p.plan("acme").env["ER_TF_PATH"],
            json!("/srv/shared/tf.csv")
        );
    }
}
