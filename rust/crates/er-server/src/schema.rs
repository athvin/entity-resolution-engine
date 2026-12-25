//! Schema reconciliation as the control plane drives it.
//!
//! The reconciler itself lives in `er-entity-diff` (one declarative pass:
//! compare the live store with the catalog compiled into this binary, apply
//! the safe statements, refuse the breaking ones, write the store's own
//! `schema_migrations` ledger). This module is the four places er-server calls
//! it, and the per-tenant bookkeeping around the lake half:
//!
//! - **Boot and `er-server migrate`** reconcile `public.*` ([`crate::pg::ensure_schema`]).
//! - **Every lake job reconciles its lake first**, inside its first
//!   lake-touching task and through that task's own session: the
//!   `reconcile_schema` source of `train`, `lake_maintain`, `profile` and
//!   `lake_migrate`, and the `init` task of `run_all_*`, `correct` and
//!   `apply_corrections` (#1288). This runs under the queue's
//!   one-active-job-per-dataset rule, which is the writer lock. A breaking
//!   difference fails the job with `ERR_SCHEMA_BREAKING` rather than running
//!   the new engine against an old table.
//! - **Provisioning** reconciles the new lake before the org is promoted to
//!   `active`, so a tenant never starts with a lake whose tables the first run
//!   would have to create.
//! - **The deploy plans and fans out**: [`plan_tenant_migrations`] checks every
//!   active dataset read-only before upgrade; [`enqueue_tenant_migrations`] and
//!   [`wait_for_tenant_migrations`] apply through low-priority, idempotent jobs
//!   after upgrade and in the drift CronJob. Busy datasets defer without failing.
//!
//! The control plane caches each lake's position in `tenant_schema_states`
//! ([`record_tenant_state`]) so the report and the drift check never open a
//! lake; the lake's ledger stays authoritative.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::pg;

type PgError = tokio_postgres::Error;

/// What the ledgers record as the writer: this binary and its version.
#[must_use]
pub fn applied_by() -> String {
    format!("er-server {}", env!("CARGO_PKG_VERSION"))
}

/// The lake catalog version this binary carries.
#[must_use]
pub fn lake_catalog_hash() -> String {
    er_entity_diff::catalog_hash(
        &er_entities::catalog::catalog(),
        er_entity_spec::Store::Duckdb,
    )
}

/// The control-plane catalog version this binary carries, as the ledger records
/// it. The sibling of [`lake_catalog_hash`], for the half that lives in
/// Postgres.
#[must_use]
pub fn control_catalog_hash() -> String {
    er_entity_diff::catalog_hash(
        &er_entities::catalog::catalog(),
        er_entity_spec::Store::Postgres,
    )
}

/// Open a lake read-write from a stored env blob: `ER_LAKE_CATALOG` (ATTACH
/// metadata) + `ER_LAKE_DATA_PATH` (Parquet location), plus the optional
/// `ER_LAKE_CATALOG_SCHEMA` — DuckLake's `METADATA_SCHEMA`, the per-lake
/// schema of catalog tables inside a shared Postgres metadata database. (Not
/// `ER_LAKE_METADATA_SCHEMA`, which despite its name is where the *user
/// tables* live and belongs to the read path.) Blocking: call it from
/// `spawn_blocking`. Errors use the dispatcher's "open lake: ..." convention
/// so failure classification is unchanged.
///
/// # Errors
/// A missing env key, or a lake that will not open.
pub(crate) fn open_lake_env(env: &Value) -> Result<dedupe_core::Session, String> {
    let catalog = env_str(env, "ER_LAKE_CATALOG").ok_or("org env missing ER_LAKE_CATALOG")?;
    let data_path = env_str(env, "ER_LAKE_DATA_PATH").ok_or("org env missing ER_LAKE_DATA_PATH")?;
    let catalog_schema = env_str(env, "ER_LAKE_CATALOG_SCHEMA").filter(|s| !s.is_empty());
    er_cli::open_lake_with(catalog, data_path, catalog_schema).map_err(|e| {
        crate::provision::redact_catalog_password(&format!("open lake: {e:#}"), catalog)
    })
}

/// Reconcile an org's lake, opened from its env (`ER_LAKE_CATALOG` +
/// `ER_LAKE_DATA_PATH`, plus `ER_LAKE_CATALOG_SCHEMA` when the lake shares a
/// metadata database), to the compiled-in catalog. Blocking: call it from
/// `spawn_blocking`. Returns the job-failure text on any failure, in the
/// dispatcher's convention: "open lake: ..." (transient, retried) or
/// "ERR_SCHEMA_BREAKING: ..." (terminal; a rebuild is needed).
///
/// # Errors
/// A missing env key, a lake that will not open, a breaking difference, or a
/// DDL/ledger failure — each as a message `engine_error_class` can classify.
pub fn reconcile_lake_env(env: &Value) -> Result<er_entity_diff::Reconciled, String> {
    let session = open_lake_env(env)?;
    er_entity_diff::reconcile_lake(
        session.connection(),
        &er_entities::catalog::catalog(),
        &applied_by(),
    )
    .map_err(|e| match e {
        // The breaking message already lists every difference.
        e @ er_entity_diff::ReconcileError::Breaking(_) => e.to_string(),
        other => format!("lake schema: {}", crate::errfmt::chain(&other)),
    })
}

/// Plan one lake against this binary's catalog without writing to it.
/// Stage-owned relations are excluded exactly as they are for `er-entity migrate`.
///
/// # Errors
/// A missing or inaccessible lake, or a schema introspection failure.
pub fn plan_lake_env(env: &Value) -> Result<er_entity_diff::MigrationPlan, String> {
    let session = crate::read::open_org_lake(env)?;
    let catalog = er_entities::catalog::catalog();
    let stage: std::collections::BTreeSet<String> =
        er_schema::model::stage_owned().into_iter().collect();
    let owned = er_entity_diff::catalog_without(&catalog, er_entity_spec::Store::Duckdb, &stage)
        .map_err(|e| {
            format!(
                "building the lake migration catalog: {}",
                crate::errfmt::chain(&e)
            )
        })?;
    let relations = er_entity_diff::lake_relations(&catalog);
    let live =
        er_entity_diff::read_lake_columns(session.connection(), &relations).map_err(|e| {
            crate::provision::redact_catalog_password(
                &format!("reading the lake schema: {}", crate::errfmt::chain(&e)),
                env_str(env, "ER_LAKE_CATALOG").unwrap_or_default(),
            )
        })?;
    Ok(er_entity_diff::plan_migration(
        &owned,
        er_entity_spec::Store::Duckdb,
        &live,
    ))
}

fn plan_report(
    org: String,
    planned: Result<er_entity_diff::MigrationPlan, String>,
) -> TenantReport {
    let (outcome, detail) = match planned {
        Ok(plan) if !plan.breaking.is_empty() => (
            "breaking",
            er_entity_diff::ReconcileError::Breaking(plan.breaking).to_string(),
        ),
        Ok(plan) if plan.statements.is_empty() => ("current", "nothing pending".to_string()),
        Ok(plan) => (
            "expand",
            plan.statements
                .iter()
                .map(|statement| statement.sql.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        Err(error) => ("error", error),
    };
    TenantReport {
        org,
        job_id: String::new(),
        outcome: outcome.to_string(),
        detail,
    }
}

/// Plan every active dataset directly, without enqueueing behind its writer.
///
/// # Errors
/// Propagates org/dataset reads; a planning task failure becomes an `error` row.
pub async fn plan_tenant_migrations(
    client: &tokio_postgres::Client,
) -> Result<Vec<TenantReport>, PgError> {
    let mut report = Vec::new();
    for org in pg::list_orgs(client).await? {
        if org.state != "active" {
            continue;
        }
        let datasets = pg::list_datasets(client, &org.id).await?;
        let has_datasets = !datasets.is_empty();
        let mut targets = Vec::new();
        for dataset in datasets {
            if dataset.state == "active" {
                targets.push((format!("{}/{}", org.name, dataset.name), dataset.lake_env()));
            }
        }
        if !has_datasets && let Some(org) = pg::get_org_by_id(client, &org.id).await? {
            targets.push((org.name.clone(), org.lake_env()));
        }
        for (name, env) in targets {
            let planned = match er_obs::spawn_blocking_in_span(move || plan_lake_env(&env)).await {
                Ok(planned) => planned,
                Err(e) => Err(format!("lake planning task: {e}")),
            };
            report.push(plan_report(name, planned));
        }
    }
    report.sort_by(|a, b| a.org.cmp(&b.org));
    Ok(report)
}

/// The `tenant_schema_states` row a reconciliation outcome maps to:
/// `(status, catalog_hash, detail)`.
#[must_use]
pub fn tenant_state(
    outcome: &Result<er_entity_diff::Reconciled, String>,
) -> (&'static str, String, String) {
    match outcome {
        Ok(r) => (r.status(), r.catalog_hash.clone(), r.detail()),
        Err(message) if message.starts_with("ERR_SCHEMA_BREAKING") => {
            ("breaking", lake_catalog_hash(), message.clone())
        }
        Err(message) => ("error", lake_catalog_hash(), message.clone()),
    }
}

/// Record (upsert) a tenant lake's schema position in the control plane.
///
/// # Errors
/// Propagates the upsert error.
pub async fn record_tenant_state(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    status: &str,
    catalog_hash: &str,
    detail: Option<&str>,
) -> Result<(), PgError> {
    match dataset_id {
        Some(ds) => {
            er_entities::tenant_schema_state::create::upsert(
                client,
                &er_ids::new_v7(),
                org_id,
                ds,
                catalog_hash,
                status,
                detail,
            )
            .await?;
        }
        None => {
            er_entities::tenant_schema_state::create::upsert_org_level(
                client,
                &er_ids::new_v7(),
                org_id,
                catalog_hash,
                status,
                detail,
            )
            .await?;
        }
    }
    Ok(())
}

/// The job kind the deploy's tenant sweep enqueues: reconcile the lake and stop.
/// Every other lake kind reconciles first too; this one exists so a tenant with
/// no scheduled work is migrated within the deploy rather than at its next run.
pub const LAKE_MIGRATE_KIND: &str = "lake_migrate";

/// Customer and scheduled work use priority 0; a deploy sweep must not jump them.
const LAKE_MIGRATE_PRIORITY: i64 = -1;

/// One line of the tenant report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantReport {
    pub org: String,
    /// Empty for a read-only plan, which creates no job.
    pub job_id: String,
    /// `current` | `migrated` | `expand` | `busy` | `breaking` | `error`.
    pub outcome: String,
    pub detail: String,
}

impl TenantReport {
    /// Whether this line must refuse the release. Busy work remains queued or
    /// running, and an expand plan is safe to apply after the new pod is up.
    #[must_use]
    pub fn failed(&self) -> bool {
        matches!(self.outcome.as_str(), "breaking" | "error")
    }
}

async fn enqueue_tenant_migration(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: Option<&str>,
    family: &str,
) -> Result<crate::Job, PgError> {
    let latest = er_entities::job::read::latest_for_idempotency_family(
        client,
        org_id,
        dataset_id,
        LAKE_MIGRATE_KIND,
        family,
    )
    .await?
    .into_iter()
    .next();
    let key = match latest {
        Some(job) if matches!(job.state.as_str(), "succeeded" | "failed" | "canceled") => {
            format!("{family}:after:{}", job.id)
        }
        Some(job) => job.idempotency_key.unwrap_or_else(|| family.to_string()),
        None => family.to_string(),
    };
    pg::enqueue(
        client,
        org_id,
        dataset_id,
        LAKE_MIGRATE_KIND,
        LAKE_MIGRATE_PRIORITY,
        Some(&key),
        None,
        pg::Provenance::actor("er-server migrate-tenants"),
    )
    .await
}

/// Enqueue one `lake_migrate` job per ACTIVE DATASET of each active org — each
/// dataset is its own lake, and each lake has its own position. Suspended and
/// provisioning orgs/datasets are skipped: a suspended lake migrates on resume
/// (every job reconciles first), a provisioning one is reconciled by
/// provisioning. The report labels rows `org/dataset`.
///
/// A retry returns the active generation. Once that generation is terminal, the
/// next sweep uses a deterministic successor key so drift detection still runs.
///
/// # Errors
/// Propagates the org/dataset list or enqueue error.
pub async fn enqueue_tenant_migrations(
    client: &tokio_postgres::Client,
) -> Result<Vec<(String, crate::Job)>, PgError> {
    let mut jobs = Vec::new();
    let catalog_hash = lake_catalog_hash();
    for org in pg::list_orgs(client).await? {
        if org.state != "active" {
            continue;
        }
        let datasets = pg::list_datasets(client, &org.id).await?;
        if datasets.is_empty() {
            // An org the convergence sweep has not met yet (created since the
            // last boot) still has an org-level lake position: sweep it as one
            // org-level job, which the dispatcher runs on the org env.
            let family = format!("lake-migrate:{catalog_hash}:org:{}", org.id);
            let job = enqueue_tenant_migration(client, &org.id, None, &family).await?;
            jobs.push((org.name, job));
            continue;
        }
        for dataset in datasets {
            if dataset.state != "active" {
                continue;
            }
            let family = format!("lake-migrate:{catalog_hash}:dataset:{}", dataset.id);
            let job = enqueue_tenant_migration(client, &org.id, Some(&dataset.id), &family).await?;
            jobs.push((format!("{}/{}", org.name, dataset.name), job));
        }
    }
    Ok(jobs)
}

fn terminal_outcome(
    state: &str,
    error_detail: Option<&str>,
    position: Option<&(String, Option<String>)>,
) -> (String, String) {
    if state == "succeeded" {
        return match position {
            Some((status, detail)) => (status.clone(), detail.clone().unwrap_or_default()),
            None => (
                "error".to_string(),
                "job succeeded without a tenant position".to_string(),
            ),
        };
    }
    let breaking = error_detail.is_some_and(|detail| detail.starts_with("ERR_SCHEMA_BREAKING"));
    let detail = error_detail
        .map(str::to_owned)
        .or_else(|| position.and_then(|(_, detail)| detail.clone()))
        .unwrap_or_else(|| format!("job {state}"));
    (
        if breaking { "breaking" } else { "error" }.to_string(),
        detail,
    )
}

/// Wait for the sweep's jobs to reach a terminal state (the dispatcher runs
/// them; this only watches), then read each tenant's recorded position. A job
/// still queued or running at the deadline reports `busy` without failing the
/// release; it remains live, and the next event on that tenant finishes the work.
///
/// # Errors
/// Propagates a job or state read error.
pub async fn wait_for_tenant_migrations(
    client: &tokio_postgres::Client,
    jobs: &[(String, crate::Job)],
    timeout: Duration,
) -> Result<Vec<TenantReport>, PgError> {
    let deadline = Instant::now() + timeout;
    let mut pending: Vec<(String, crate::Job)> = jobs.to_vec();
    let mut finished: Vec<(String, crate::Job)> = Vec::new();
    while !pending.is_empty() && Instant::now() < deadline {
        let mut still = Vec::new();
        for (org, job) in pending {
            match pg::get_job(client, &job.org_id, &job.id).await? {
                Some(j) if matches!(j.state.as_str(), "succeeded" | "failed" | "canceled") => {
                    finished.push((org, j));
                }
                Some(j) => still.push((org, j)),
                // Deleted underneath us: nothing more to wait for.
                None => finished.push((org, job)),
            }
        }
        pending = still;
        if !pending.is_empty() {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    // Keyed by dataset id where the row has one (the per-dataset position), by
    // org id for org-level rows — matching how the sweep's jobs were scoped.
    let positions: std::collections::BTreeMap<String, (String, Option<String>)> =
        er_entities::tenant_schema_state::read::list(client)
            .await?
            .into_iter()
            .map(|s| (s.dataset_id.unwrap_or(s.org_id), (s.status, s.detail)))
            .collect();
    let mut report: Vec<TenantReport> = finished
        .into_iter()
        .map(|(org, job)| {
            let key = job.dataset_id.clone().unwrap_or_else(|| job.org_id.clone());
            let (outcome, detail) =
                terminal_outcome(&job.state, job.error_detail.as_deref(), positions.get(&key));
            TenantReport {
                org,
                job_id: job.id,
                outcome,
                detail,
            }
        })
        .chain(pending.into_iter().map(|(org, job)| TenantReport {
            org,
            job_id: job.id,
            outcome: "busy".to_string(),
            detail: format!(
                "job still {} at the deadline; reconciliation remains pending",
                job.state
            ),
        }))
        .collect();
    report.sort_by(|a, b| a.org.cmp(&b.org));
    Ok(report)
}

/// The report as the hook's log prints it: one line per tenant.
#[must_use]
pub fn render_report(report: &[TenantReport]) -> String {
    use std::fmt::Write as _;
    let width = report.iter().map(|r| r.org.len()).max().unwrap_or(6).max(6);
    let mut out = format!("{:<width$}  {:<9}  detail\n", "tenant", "outcome");
    for r in report {
        let _ = writeln!(out, "{:<width$}  {:<9}  {}", r.org, r.outcome, r.detail);
    }
    out
}

fn env_str<'a>(env: &'a Value, key: &str) -> Option<&'a str> {
    env.get(key).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_state_classifies_the_outcome() {
        let ok = Ok(er_entity_diff::Reconciled {
            catalog_hash: "h".to_string(),
            applied: Vec::new(),
            ahead: Vec::new(),
            ledger_was_current: true,
        });
        let (status, hash, detail) = tenant_state(&ok);
        assert_eq!(
            (status, hash.as_str(), detail.as_str()),
            ("current", "h", "nothing pending")
        );
        let breaking: Result<er_entity_diff::Reconciled, String> =
            Err("ERR_SCHEMA_BREAKING: 1 difference(s)".to_string());
        assert_eq!(tenant_state(&breaking).0, "breaking");
        let err: Result<er_entity_diff::Reconciled, String> = Err("open lake: boom".to_string());
        let (status, hash, _) = tenant_state(&err);
        assert_eq!(status, "error");
        assert_eq!(hash, lake_catalog_hash());
    }

    #[test]
    fn the_report_fails_only_on_breaking_or_error() {
        let line = |outcome: &str| TenantReport {
            org: "acme".to_string(),
            job_id: "j".to_string(),
            outcome: outcome.to_string(),
            detail: String::new(),
        };
        assert!(!line("current").failed());
        assert!(!line("migrated").failed());
        assert!(line("breaking").failed());
        assert!(line("error").failed());
        assert!(!line("busy").failed());
        assert!(!line("expand").failed());
        let text = render_report(&[line("migrated")]);
        assert!(text.starts_with("tenant  outcome    detail\n"), "{text:?}");
        assert!(text.contains("acme    migrated"), "{text:?}");
    }

    #[test]
    fn terminal_failures_do_not_inherit_a_stale_current_position() {
        let cached = ("current".to_string(), Some("nothing pending".to_string()));
        let (outcome, detail) = terminal_outcome("failed", Some("open lake: boom"), Some(&cached));
        assert_eq!(outcome, "error");
        assert_eq!(detail, "open lake: boom");

        let (outcome, _) = terminal_outcome("canceled", None, Some(&cached));
        assert_eq!(outcome, "error");

        let (outcome, _) = terminal_outcome(
            "failed",
            Some("ERR_SCHEMA_BREAKING: retyped snapshot_start"),
            Some(&cached),
        );
        assert_eq!(outcome, "breaking");
    }

    #[test]
    fn reconcile_refuses_an_env_without_a_lake() {
        let err = reconcile_lake_env(&serde_json::json!({})).unwrap_err();
        assert_eq!(err, "org env missing ER_LAKE_CATALOG");
    }
}
