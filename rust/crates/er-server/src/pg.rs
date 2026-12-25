//! The Postgres-backed control-plane store (P3): the schema (orgs, jobs,
//! api_keys, config_versions), the SKIP-LOCKED job queue, SHA-256 API-key
//! mint/lookup/revoke, and the config-version registry — a Rust (tokio-postgres)
//! port of `server/src/erserver/` `db.py`, `queue.py`, `auth.py`, `configsvc.py`.
//! The two queue correctness constraints are enforced by Postgres, not code: at
//! most one ACTIVE job per org (single-writer per tenant) and at most one job per
//! `(org, idempotency_key)`.
//!
//! This is the production queue backend; the HTTP job handlers route here when
//! `AppState` carries a DSN (connect-per-request). The in-memory store in
//! `lib.rs` remains for the network-free HTTP unit tests. Gated tests:
//! `tests/pg_e2e.rs` (the queue directly) and `tests/pg_http.rs` (the queue
//! through the HTTP surface), both behind `ER_TEST_PG_DSN`.

use tokio_postgres::{Client, Error as PgError, GenericClient};

use crate::Job;

/// Render a timestamp the way the entity wire contract declares (RFC 3339 /
/// OpenAPI `date-time`), for the projection structs that carry text timestamps.
#[must_use]
pub fn ts(t: &chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

pub const QUEUED: &str = "queued";
pub const DISPATCHING: &str = "dispatching";

// The control-plane schema is the generated baseline: every `public.*` table's
// DDL in FK-dependency order, emitted from the entity catalog by er-entity-gen
// (`er_entities::schema::POSTGRES_BASELINE`). No schema is hand-written here.

// The job queue's SQL and row mapping are generated from entities/job/ — the five
// functions below are thin wrappers over `er_entities::job::*`.

/// Connect to the control-plane database, spawning the connection driver.
///
/// # Errors
/// Propagates the planning or connection error; a `sslmode=verify-full` DSN
/// fails here when its `sslrootcert` bundle is absent or unreadable.
pub async fn connect(dsn: &str) -> Result<Client, er_pg_tls::Error> {
    // Dropping the JoinHandle detaches the driver task, which is the behaviour
    // the spawned-and-ignored connection had: it runs until the client drops.
    let (client, _driver) = er_pg_tls::connect(dsn).await?;
    Ok(client)
}

/// Why the control-plane schema could not be ensured at boot.
#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    /// The baseline replay or the reconciler's own queries failed.
    #[error("ensuring the control-plane schema")]
    Postgres(#[from] PgError),
    /// The live schema differs from the catalog in a way the reconciler refuses
    /// to auto-apply (`ERR_SCHEMA_BREAKING`): the boot stops, and an operator
    /// writes the migration by hand; the next boot verifies the result.
    #[error("the control-plane schema needs a hand-written migration")]
    Reconcile(#[from] er_entity_diff::ReconcileError),
    /// The concurrent index phase could not acquire its session lock.
    #[error("acquiring the control-plane index-build lock timed out")]
    IndexLockTimeout,
    /// An online index read, statement, transaction, or ledger write failed.
    #[error("applying an online control-plane index change")]
    IndexPostgres(#[source] PgError),
    /// An index name, relation, or constraint shape is unsafe to mutate.
    #[error("refusing unsafe reconciliation of index {name}: {reason}")]
    UnsafeIndex { name: String, reason: String },
    /// A contract fixup — one that removes something an older release still
    /// reads — was reached on a store that has no record of the release which
    /// stopped reading it. Running it would break whatever is still serving
    /// that older catalog, so the boot stops instead.
    ///
    /// The remedy is to deploy the expand release first and let it reach this
    /// store, which is the two-release discipline the guard exists to enforce.
    /// Display carries no source: the reporters walk the chain.
    #[error(
        "fixup {fixup} removes something the release before {after} still reads, \
         and this store has no record of {after} — deploy that release first"
    )]
    ContractNotReady { fixup: String, after: String },
    /// A database-backed worker still runs an unknown or older image.
    #[error(
        "{relation} {id} is active on image {actual:?}, not the retired-release build {expected}"
    )]
    BuildNotRetired {
        relation: &'static str,
        id: String,
        actual: Option<String>,
        expected: String,
    },
}

/// Ensure the control-plane schema under the advisory-lock bootstrap (db.py
/// `ensure_schema`): the API and dispatcher both ensure the schema at boot, and
/// schema changes serialize rather than racing each other.
///
/// Preflight reads the full column/trigger plan, constraint parity, and valid
/// declared indexes. A current or ahead store skips baseline and index DDL, so an old
/// binary cannot replace a newer history function. Otherwise the baseline
/// provisions missing tables and the reconciler applies additive columns under
/// the same advisory lock, recording each statement in
/// `public.schema_migrations`; a breaking difference stops the boot. Missing,
/// changed, and invalid indexes on existing tables are rebuilt concurrently
/// outside a transaction, serialized by a session-scoped index-build advisory
/// lock. Undeclared indexes are left alone unless an exact removal is approved.
///
/// # Errors
/// A DDL / transaction error, or a breaking difference the reconciler refuses.
const LOCK_TIMEOUT: &str = "5s";
// Six booters recovering an aged store can queue behind legitimate DDL and
// index work for more than fifteen seconds; twelve attempts bound that wait at
// roughly one minute rather than failing a healthy concurrent deployment.
const LOCK_ATTEMPTS: usize = 12;

/// Ensure the control-plane schema with bounded lock waits and retries.
///
/// # Errors
/// A DDL / transaction error, or a breaking difference the reconciler refuses.
pub async fn ensure_schema(client: &mut Client) -> Result<(), SchemaError> {
    ensure_schema_with_lock_timeout(client, LOCK_TIMEOUT).await
}

fn lock_timed_out(error: &SchemaError) -> bool {
    if matches!(error, SchemaError::IndexLockTimeout) {
        return true;
    }
    let (SchemaError::Postgres(error)
    | SchemaError::IndexPostgres(error)
    | SchemaError::Reconcile(er_entity_diff::ReconcileError::Postgres(error))) = error
    else {
        return false;
    };
    error.code() == Some(&tokio_postgres::error::SqlState::LOCK_NOT_AVAILABLE)
        || error.code() == Some(&tokio_postgres::error::SqlState::T_R_DEADLOCK_DETECTED)
}

/// Ensure the control-plane schema with an explicit lock timeout.
///
/// # Errors
/// A DDL / transaction error, or a breaking difference the reconciler refuses.
pub async fn ensure_schema_with_lock_timeout(
    client: &mut Client,
    timeout: &str,
) -> Result<(), SchemaError> {
    ensure_schema_with_approved_index_removals(client, timeout, &[]).await
}

/// Ensure the schema and explicitly approve drops of otherwise unowned indexes
/// by `(relation, name)`. Normal boots pass no approvals: an undeclared live
/// index may belong to a newer release during rollback and is left alone.
///
/// # Errors
/// A DDL / transaction error, an unsafe approved removal, or a breaking schema
/// difference the reconciler refuses.
pub async fn ensure_schema_with_approved_index_removals(
    client: &mut Client,
    timeout: &str,
    approved_removals: &[(&str, &str)],
) -> Result<(), SchemaError> {
    for attempt in 1..=LOCK_ATTEMPTS {
        match ensure_schema_once(client, timeout, approved_removals).await {
            Ok(()) => return Ok(()),
            Err(error) if lock_timed_out(&error) && attempt < LOCK_ATTEMPTS => {
                tracing::warn!(attempt, "schema migration hit a retryable lock conflict");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("the lock retry loop returns on success or its final failure")
}

async fn ensure_schema_once(
    client: &mut Client,
    timeout: &str,
    approved_removals: &[(&str, &str)],
) -> Result<(), SchemaError> {
    client
        .execute("SELECT set_config('lock_timeout', $1, false)", &[&timeout])
        .await?;
    let catalog = er_entities::catalog::catalog();
    let relations = er_entity_diff::postgres_relations(&catalog);
    let live = er_entity_diff::read_postgres_schema(client, &relations).await?;
    let plan = er_entity_diff::plan_postgres_migration(&catalog, &live);
    let constraints_current = catalog
        .for_store(er_entity_spec::Store::Postgres)
        .into_iter()
        .all(|entity| {
            entity.columns.iter().all(|column| {
                (column.accepted_values.is_none()
                    || live.constraints.contains(&(
                        entity.relation.clone(),
                        column.name.clone(),
                        "c".to_string(),
                    )))
                    && (column.references.is_none()
                        || live.constraints.contains(&(
                            entity.relation.clone(),
                            column.name.clone(),
                            "f".to_string(),
                        )))
            })
        });
    let existing_relations = live.columns.keys().cloned().collect();
    let indexes_current =
        postgres_index_plan(&live, &existing_relations, approved_removals)?.is_empty();
    let mut deferred: Vec<&str> = Vec::new();
    if !plan.is_empty() || !indexes_current || !constraints_current {
        let tx = client.transaction().await?;
        tx.execute(
            "SELECT pg_advisory_xact_lock(hashtext('erserver.ensure_schema'), 0)",
            &[],
        )
        .await?;
        // Suppress the DDL ledger for an idempotent baseline replay so a
        // migration boot does not fill it with no-op events.
        tx.batch_execute("SET LOCAL er.ddl_log_skip = 'on'").await?;
        // A table constraint can reference a column the live store does not
        // have yet. `IF NOT EXISTS` only skips an existing relation; on a live
        // older store the statement still resolves its column list and fails
        // with undefined_column. Defer those statements (under a savepoint, so
        // the transaction survives) and replay them after the reconciler.
        for stmt in er_entities::schema::POSTGRES_BASELINE {
            tx.batch_execute("SAVEPOINT baseline_stmt").await?;
            match tx.batch_execute(stmt).await {
                Ok(()) => {
                    tx.batch_execute("RELEASE SAVEPOINT baseline_stmt").await?;
                }
                Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNDEFINED_COLUMN) => {
                    tx.batch_execute("ROLLBACK TO SAVEPOINT baseline_stmt")
                        .await?;
                    deferred.push(stmt);
                }
                Err(e) => return Err(e.into()),
            }
        }
        tx.commit().await?;
    }
    // The reconciler's ADD COLUMNs are real migrations: ledgered, and visible
    // to the DDL event triggers.
    // Constraint surgery the reconciler would refuse (a SET NOT NULL against a
    // tightened declaration) runs before it; see `crate::fixups`.
    // The convergence sweep runs HERE, ahead of both the fixups and the
    // reconciler, because `0004_dataset_id_required` fills `dataset_id` from
    // each org's `default` dataset and cannot do that before the dataset
    // exists. It is an every-boot DO-NOTHING-on-existing converge either way,
    // so running it earlier costs nothing and orders the dependency properly.
    crate::fixups::ensure_default_datasets(client).await?;
    crate::fixups::apply_fixups(client, crate::fixups::Phase::BeforeReconcile).await?;
    let reconciled = er_entity_diff::reconcile_postgres(
        client,
        &er_entities::catalog::catalog(),
        &crate::schema::applied_by(),
    )
    .await?;
    if !reconciled.applied.is_empty() {
        tracing::info!(detail = %reconciled.detail(), "the control-plane schema was migrated");
    }
    for ahead in &reconciled.ahead {
        tracing::warn!(
            relation = %ahead.relation,
            detail = %ahead.message,
            "the control-plane schema is ahead of this build"
        );
    }
    // Baseline constraints deferred above replay strictly after the reconciler
    // adds their columns, and before the AfterReconcile fixups.
    if !deferred.is_empty() {
        let tx = client.transaction().await?;
        // The SAME advisory lock every other phase takes. Without it this was
        // the one phase of `ensure_schema` running unserialised, and it really
        // does deadlock: `pg_schema_race.rs` reproduces it with six concurrent
        // boots against an aged store, as two processes each holding a weaker
        // lock on `public.jobs` and both upgrading to ShareRowExclusiveLock.
        // Two boots are not enough to see it — they stay naturally offset,
        // because phases 1-3 serialise them — which is exactly why it survived
        // this long.
        tx.execute(
            "SELECT pg_advisory_xact_lock(hashtext('erserver.ensure_schema'), 0)",
            &[],
        )
        .await?;
        tx.batch_execute("SET LOCAL er.ddl_log_skip = 'on'").await?;
        for stmt in &deferred {
            tx.batch_execute(stmt).await?;
        }
        tx.commit().await?;
        tracing::info!(
            count = deferred.len(),
            "baseline constraints replayed after reconcile (new columns)"
        );
    }
    if !indexes_current {
        apply_indexes(client, &existing_relations, timeout, approved_removals).await?;
    }
    // Data work that needs the reconciler's ADD COLUMNs (backfills) runs after
    // it, and then the convergence ensures (every boot, not semantics-once).
    crate::fixups::apply_fixups(client, crate::fixups::Phase::AfterReconcile).await?;
    // Every Salesforce connection gets its generic `connections` row (#1604):
    // the ones that predate it on the first boot, and any an older release
    // registered during a rolling deploy on every boot after. A converge, not
    // a fixup, for exactly that second reason.
    let adopted = adopt_salesforce_connections(&*client).await?;
    if adopted > 0 {
        tracing::info!(
            count = adopted,
            "salesforce connections adopted as connections"
        );
    }
    // An org created by THIS boot's reconcile cannot exist (reconcile does
    // not create orgs), so one converge per boot is enough — but it is kept
    // idempotent so moving it never becomes a correctness question.
    Ok(())
}

fn concurrent_index_sql(sql: &str) -> String {
    if let Some(rest) = sql.strip_prefix("CREATE UNIQUE INDEX ") {
        format!("CREATE UNIQUE INDEX CONCURRENTLY {rest}")
    } else if let Some(rest) = sql.strip_prefix("CREATE INDEX ") {
        format!("CREATE INDEX CONCURRENTLY {rest}")
    } else {
        sql.to_string()
    }
}

#[derive(Debug)]
enum IndexOperation {
    Drop {
        relation: String,
        name: String,
        concurrent: bool,
    },
    Create {
        index: &'static er_entities::schema::PostgresIndex,
        concurrent: bool,
    },
}

impl IndexOperation {
    fn relation(&self) -> &str {
        match self {
            Self::Drop { relation, .. } => relation,
            Self::Create { index, .. } => index.relation,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Drop { name, .. } => name,
            Self::Create { index, .. } => index.name,
        }
    }

    fn concurrent(&self) -> bool {
        match self {
            Self::Drop { concurrent, .. } | Self::Create { concurrent, .. } => *concurrent,
        }
    }

    fn sql(&self) -> String {
        match self {
            Self::Drop {
                name, concurrent, ..
            } => {
                let concurrently = if *concurrent { "CONCURRENTLY " } else { "" };
                let quoted = name.replace('"', "\"\"");
                format!("DROP INDEX {concurrently}IF EXISTS public.\"{quoted}\";")
            }
            Self::Create { index, concurrent } => {
                if *concurrent {
                    concurrent_index_sql(index.sql)
                } else {
                    index.sql.to_string()
                }
            }
        }
    }
}

fn unsafe_index(name: &str, reason: impl Into<String>) -> SchemaError {
    SchemaError::UnsafeIndex {
        name: name.to_string(),
        reason: reason.into(),
    }
}

fn postgres_index_plan(
    live: &er_entity_diff::LivePostgres,
    existing_relations: &std::collections::BTreeSet<String>,
    approved_removals: &[(&str, &str)],
) -> Result<Vec<IndexOperation>, SchemaError> {
    let mut names = std::collections::BTreeSet::new();
    for index in er_entities::schema::POSTGRES_INDEXES {
        if !names.insert(index.name) {
            return Err(unsafe_index(
                index.name,
                "the catalog declares the name twice",
            ));
        }
    }
    for (_, name) in approved_removals {
        if names.contains(name) {
            return Err(unsafe_index(
                name,
                "an approved removal also names a declared index",
            ));
        }
    }

    let mut plan = Vec::new();
    for index in er_entities::schema::POSTGRES_INDEXES {
        let concurrent = existing_relations.contains(index.relation);
        let Some(current) = live.indexes.get(index.name) else {
            plan.push(IndexOperation::Create { index, concurrent });
            continue;
        };
        if current.relation != index.relation {
            return Err(unsafe_index(
                index.name,
                format!(
                    "the live index belongs to {}, but the catalog declares it on {}",
                    current.relation, index.relation
                ),
            ));
        }
        let wanted = er_entity_diff::normalize_postgres_index_definition(index.sql);
        if current.valid && current.definition == wanted {
            continue;
        }
        if current.constraint_backed {
            return Err(unsafe_index(
                index.name,
                "the index backs a Postgres constraint",
            ));
        }
        plan.push(IndexOperation::Drop {
            relation: index.relation.to_string(),
            name: index.name.to_string(),
            concurrent,
        });
        plan.push(IndexOperation::Create { index, concurrent });
    }

    for (relation, name) in approved_removals {
        let Some(current) = live.indexes.get(*name) else {
            continue;
        };
        if current.relation != *relation {
            return Err(unsafe_index(
                name,
                format!(
                    "the approval names {relation}, but the live index belongs to {}",
                    current.relation
                ),
            ));
        }
        if current.constraint_backed {
            return Err(unsafe_index(
                name,
                "an approved removal cannot drop a constraint-backed index",
            ));
        }
        plan.push(IndexOperation::Drop {
            relation: (*relation).to_string(),
            name: (*name).to_string(),
            concurrent: existing_relations.contains(*relation),
        });
    }
    Ok(plan)
}

/// The complete ordered deployment footprint, not only the catalog column diff.
pub async fn complete_migration_plan(
    client: &Client,
) -> Result<er_entity_diff::MigrationPlan, SchemaError> {
    let catalog = er_entities::catalog::catalog();
    let relations = er_entity_diff::postgres_relations(&catalog);
    let live = er_entity_diff::read_postgres_schema(client, &relations).await?;
    let existing_relations = live.columns.keys().cloned().collect();
    let indexes = postgres_index_plan(&live, &existing_relations, &[])?;
    let mut plan = er_entity_diff::plan_postgres_migration(&catalog, &live);
    let mut mutations = Vec::new();

    for entity in catalog.for_store(er_entity_spec::Store::Postgres) {
        let columns = live.columns.get(&entity.relation);
        for column in &entity.columns {
            let column_present = columns.is_some_and(|columns| {
                columns
                    .iter()
                    .any(|live_column| live_column.name == column.name)
            });
            for (contype, required) in [
                ("c", column.accepted_values.is_some()),
                ("f", column.references.is_some()),
            ] {
                if !required
                    || live.constraints.contains(&(
                        entity.relation.clone(),
                        column.name.clone(),
                        contype.to_string(),
                    ))
                {
                    continue;
                }
                mutations.push(er_entity_diff::Mutation {
                    phase: if column_present {
                        er_entity_diff::MutationPhase::BeforeReconcile
                    } else {
                        er_entity_diff::MutationPhase::AfterReconcile
                    },
                    kind: er_entity_diff::MutationKind::Constraint,
                    relation: format!("public.{}.{}", entity.relation, column.name),
                    sql: format!("-- add {contype} constraint"),
                    additive: true,
                });
            }
        }
    }
    mutations.extend(
        crate::fixups::manifest_entries(
            client,
            crate::fixups::Phase::BeforeReconcile,
            false,
            live.columns.contains_key("fixups"),
        )
        .await?,
    );
    for statement in &plan.statements {
        mutations.push(er_entity_diff::Mutation {
            phase: er_entity_diff::MutationPhase::Reconcile,
            kind: if statement.relation.contains("history") {
                er_entity_diff::MutationKind::Companion
            } else {
                er_entity_diff::MutationKind::Column
            },
            relation: statement.relation.clone(),
            sql: statement.sql.clone(),
            additive: true,
        });
    }
    mutations.extend(
        crate::fixups::manifest_entries(
            client,
            crate::fixups::Phase::AfterReconcile,
            false,
            live.columns.contains_key("fixups"),
        )
        .await?,
    );
    for operation in indexes {
        mutations.push(er_entity_diff::Mutation {
            phase: er_entity_diff::MutationPhase::OnlineIndexes,
            kind: er_entity_diff::MutationKind::Index,
            relation: operation.relation().to_string(),
            sql: operation.sql(),
            additive: true,
        });
    }
    for phase in [
        crate::fixups::Phase::BeforeReconcile,
        crate::fixups::Phase::AfterReconcile,
    ] {
        mutations.extend(
            crate::fixups::manifest_entries(
                client,
                phase,
                true,
                live.columns.contains_key("fixups"),
            )
            .await?,
        );
    }
    mutations.push(er_entity_diff::Mutation {
        phase: er_entity_diff::MutationPhase::Contract,
        kind: er_entity_diff::MutationKind::Validation,
        relation: "public.constraints".into(),
        sql: "-- validate deferred constraints".into(),
        additive: false,
    });
    mutations.sort_by_key(|mutation| mutation.phase);
    plan.mutations = mutations;
    Ok(plan)
}

async fn acquire_index_lock(client: &Client, timeout: &str) -> Result<(), SchemaError> {
    let seconds: f64 = client
        .query_one(
            "SELECT EXTRACT(EPOCH FROM $1::text::interval)::float8",
            &[&timeout],
        )
        .await?
        .get(0);
    let timeout = std::time::Duration::from_secs_f64(seconds.max(0.0));
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        // A failed TRY ends its implicit transaction immediately. A blocking
        // pg_advisory_lock wait would retain a virtual transaction and can
        // deadlock CREATE INDEX CONCURRENTLY through the advisory wait queue.
        let acquired: bool = client
            .query_one(
                "SELECT pg_try_advisory_lock(hashtext('erserver.ensure_schema_indexes'), 0)",
                &[],
            )
            .await?
            .get(0);
        if acquired {
            return Ok(());
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(SchemaError::IndexLockTimeout);
        }
        tokio::time::sleep(std::time::Duration::from_millis(50).min(deadline - now)).await;
    }
}

fn index_phase(error: SchemaError) -> SchemaError {
    match error {
        SchemaError::Postgres(error) => SchemaError::IndexPostgres(error),
        other => other,
    }
}

async fn apply_indexes(
    client: &mut Client,
    existing_relations: &std::collections::BTreeSet<String>,
    timeout: &str,
    approved_removals: &[(&str, &str)],
) -> Result<(), SchemaError> {
    acquire_index_lock(client, timeout)
        .await
        .map_err(index_phase)?;
    let applied = apply_indexes_locked(client, existing_relations, approved_removals)
        .await
        .map_err(index_phase);
    let unlocked = client
        .execute(
            "SELECT pg_advisory_unlock(hashtext('erserver.ensure_schema_indexes'), 0)",
            &[],
        )
        .await;
    match (applied, unlocked) {
        (Err(error), _) => Err(error),
        (Ok(()), Err(error)) => Err(SchemaError::IndexPostgres(error)),
        (Ok(()), Ok(_)) => Ok(()),
    }
}

async fn record_schema_statement(
    client: &Client,
    hash: &str,
    relation: &str,
    sql: &str,
) -> Result<(), SchemaError> {
    er_entities::schema_migration::create::record(
        client,
        &er_ids::new_v7(),
        hash,
        er_entity_diff::ledger_kind(true),
        Some(&format!("public.{relation}")),
        Some(sql),
        &crate::schema::applied_by(),
    )
    .await?;
    Ok(())
}

async fn apply_indexes_locked(
    client: &mut Client,
    existing_relations: &std::collections::BTreeSet<String>,
    approved_removals: &[(&str, &str)],
) -> Result<(), SchemaError> {
    let catalog = er_entities::catalog::catalog();
    let relations = er_entity_diff::postgres_relations(&catalog);
    let live = er_entity_diff::read_postgres_schema(client, &relations).await?;
    let plan = postgres_index_plan(&live, existing_relations, approved_removals)?;
    if plan.is_empty() {
        return Ok(());
    }
    let hash = er_entity_diff::catalog_hash(&catalog, er_entity_spec::Store::Postgres);
    let mut ordinary = Vec::new();
    for operation in plan {
        if operation.concurrent() {
            let sql = operation.sql();
            client.batch_execute(&sql).await?;
            record_schema_statement(client, &hash, operation.relation(), &sql).await?;
            tracing::info!(
                relation = operation.relation(),
                index = operation.name(),
                "an online control-plane index change was applied"
            );
        } else {
            ordinary.push(operation);
        }
    }
    if ordinary.is_empty() {
        return Ok(());
    }
    let tx = client.transaction().await?;
    for operation in ordinary {
        let sql = operation.sql();
        tx.batch_execute(&sql).await?;
        record_schema_statement(tx.client(), &hash, operation.relation(), &sql).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Run the destructive schema phase after the deploy has observed retirement.
/// Database workers are checked here; serving pod identity is checked by the
/// deploy script before it invokes this command.
pub async fn migrate_contract(
    client: &mut Client,
    expected_image_digest: &str,
) -> Result<(), SchemaError> {
    ensure_schema(client).await?;
    if let Some(row) = er_entities::job::read::active_image_mismatch(client, expected_image_digest)
        .await?
        .into_iter()
        .next()
    {
        return Err(SchemaError::BuildNotRetired {
            relation: "jobs",
            id: row.id,
            actual: row.image_digest,
            expected: expected_image_digest.to_string(),
        });
    }
    if let Some(row) =
        er_entities::task_instance::read::active_image_mismatch(client, expected_image_digest)
            .await?
            .into_iter()
            .next()
    {
        return Err(SchemaError::BuildNotRetired {
            relation: "task_instances",
            id: row.id,
            actual: row.image_digest,
            expected: expected_image_digest.to_string(),
        });
    }
    crate::fixups::apply_contract_fixups(client).await?;
    validate_not_valid_constraints(client).await
}

async fn validate_not_valid_constraints(client: &mut Client) -> Result<(), SchemaError> {
    let catalog = er_entities::catalog::catalog();
    let relations = er_entity_diff::postgres_relations(&catalog);
    let rows = client
        .query(
            "SELECT c.conname::text AS name, t.relname::text AS relation \
             FROM pg_constraint c \
             JOIN pg_class t ON t.oid = c.conrelid \
             JOIN pg_namespace n ON n.oid = t.relnamespace \
             WHERE n.nspname = 'public' AND t.relname = ANY($1) \
               AND c.contype IN ('c', 'f') AND NOT c.convalidated \
             ORDER BY t.relname, c.conname",
            &[&relations],
        )
        .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let hash = er_entity_diff::catalog_hash(&catalog, er_entity_spec::Store::Postgres);
    for row in rows {
        let name: String = row.get("name");
        let relation: String = row.get("relation");
        let relation_ident = relation.replace('"', "\"\"");
        let name_ident = name.replace('"', "\"\"");
        let sql = format!(
            "ALTER TABLE public.\"{relation_ident}\" VALIDATE CONSTRAINT \"{name_ident}\";"
        );
        client.batch_execute(&sql).await?;
        record_schema_statement(client, &hash, &relation, &sql).await?;
        tracing::info!(
            relation,
            constraint = name,
            "a deferred schema constraint was validated"
        );
    }
    Ok(())
}

/// Install the DDL-ledger event triggers (`er_ddl_audit_end` / `er_ddl_audit_drop`)
/// best-effort: `CREATE EVENT TRIGGER` needs superuser/rds_superuser, which CI
/// and dev have but the app role deliberately does not. Returns `Ok(false)` on
/// insufficient privilege — the caller logs and boots on; production installs
/// through the deploy migrate Job running with the master DSN.
///
/// # Errors
/// Propagates any non-privilege DDL / transaction error.
pub async fn ensure_event_triggers(client: &mut Client) -> Result<bool, PgError> {
    let tx = client.transaction().await?;
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext('erserver.ensure_schema'), 0)",
        &[],
    )
    .await?;
    if let Err(e) = tx
        .batch_execute(er_entities::schema::POSTGRES_EVENT_TRIGGERS)
        .await
    {
        if e.code() == Some(&tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE) {
            return Ok(false);
        }
        return Err(e);
    }
    tx.commit().await?;
    Ok(true)
}

/// Declare the acting principal for this connection (`er.actor`): the history
/// triggers and the DDL ledger record it; absent, they fall back to the
/// session user. Session-scoped — safe because er-server connects per request
/// and the dispatcher owns its one connection; if pooling ever arrives, switch
/// to transaction scope (`set_config(.., true)`).
///
/// # Errors
/// Propagates the query error.
pub async fn set_actor(client: &Client, actor: &str) -> Result<(), PgError> {
    client
        .execute("SELECT set_config('er.actor', $1, false)", &[&actor])
        .await?;
    Ok(())
}

/// Connect and declare the actor in one step (the mutation-handler idiom).
///
/// # Errors
/// Propagates the connect / query error.
pub async fn connect_pg_as(dsn: &str, actor: &str) -> Result<Client, er_pg_tls::Error> {
    let client = connect(dsn).await?;
    set_actor(&client, actor).await?;
    Ok(client)
}

/// Register an org (idempotent).
///
/// # Errors
/// Propagates the insert error.
pub async fn ensure_org(client: &Client, name: &str, config_path: &str) -> Result<(), SchemaError> {
    er_entities::org::create::ensure(client, &er_ids::new_v7(), name, config_path).await?;
    // Same invariant the create-org handlers hold: an org has its `default`
    // dataset from its first moment, not at the next boot's convergence sweep.
    // Test fixtures reach the dataset-scoped routes through this helper.
    crate::fixups::ensure_default_dataset_by_name(client, name).await?;
    Ok(())
}

/// Where a job came from: who asked for it, and the trace they asked from.
///
/// Bundled rather than passed as two arguments because they are the same fact
/// from two angles — `created_by` is the durable attribution a human reads,
/// `trace_context` the correlation handle a tool follows — and they always
/// travel together off the same request. [`crate::Principal::provenance`] is
/// the only thing that should be building one from a request.
///
/// [`Default`] is the no-request case (a cron tick, a CLI sweep, the
/// dispatcher's own drain): no actor to name and no parent to claim.
#[derive(Debug, Clone, Copy, Default)]
pub struct Provenance<'a> {
    pub created_by: Option<&'a str>,
    pub trace_context: Option<&'a str>,
}

impl<'a> Provenance<'a> {
    /// Attribution without a trace — an internal caller that still names itself.
    #[must_use]
    pub fn actor(created_by: &'a str) -> Self {
        Self {
            created_by: Some(created_by),
            trace_context: None,
        }
    }
}

/// Queue one job, or return the job an identical idempotency key created
/// (queue.py `enqueue`). The org must exist (FK). `params` is the job's input
/// map (e.g. `{"skip_ingest": true}` for a publish rebuild); `None` stores `{}`.
///
/// # Errors
/// Propagates the insert/select error (incl. the FK violation for an unknown org).
#[allow(clippy::too_many_arguments)] // mirrors the statement's parameter list
pub async fn enqueue(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    kind: &str,
    priority: i64,
    idempotency_key: Option<&str>,
    params: Option<&serde_json::Value>,
    provenance: Provenance<'_>,
) -> Result<Job, PgError> {
    enqueue_with_outcome(
        client,
        org_id,
        dataset_id,
        kind,
        priority,
        idempotency_key,
        params,
        provenance,
    )
    .await
    .map(|(job, _)| job)
}

/// Return the stored job and whether this command inserted it.
#[allow(clippy::too_many_arguments)] // mirrors the statement's parameter list
pub(crate) async fn enqueue_with_outcome(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    kind: &str,
    priority: i64,
    idempotency_key: Option<&str>,
    params: Option<&serde_json::Value>,
    provenance: Provenance<'_>,
) -> Result<(Job, bool), PgError> {
    let job_id = er_ids::new_v7();
    // The statement is an idempotent upsert: a repeat idempotency key returns the
    // original row via a no-op ON CONFLICT DO UPDATE, so exactly one row comes back.
    let jobs = er_entities::job::create::enqueue(
        client,
        &job_id,
        org_id,
        dataset_id,
        kind,
        priority,
        idempotency_key,
        params,
        provenance.created_by,
        provenance.trace_context,
    )
    .await?;
    let job = jobs
        .into_iter()
        .next()
        .expect("enqueue RETURNING yields exactly one row");
    let inserted = job.id == job_id;
    Ok((job, inserted))
}

/// Queue a job that may not be claimed for `delay_seconds` (#544's purge
/// grace period). Otherwise exactly [`enqueue`].
///
/// # Errors
/// Propagates the insert error.
#[allow(clippy::too_many_arguments)] // mirrors the statement's parameter list
pub async fn enqueue_deferred(
    client: &Client,
    org_id: &str,
    dataset_id: Option<&str>,
    kind: &str,
    idempotency_key: Option<&str>,
    params: Option<&serde_json::Value>,
    delay_seconds: i64,
    provenance: Provenance<'_>,
) -> Result<Job, PgError> {
    let job_id = er_ids::new_v7();
    let jobs = er_entities::job::create::enqueue_deferred(
        client,
        &job_id,
        org_id,
        dataset_id,
        kind,
        0,
        idempotency_key,
        params,
        provenance.created_by,
        provenance.trace_context,
        delay_seconds,
    )
    .await?;
    Ok(jobs
        .into_iter()
        .next()
        .expect("enqueue RETURNING yields exactly one row"))
}

/// Claim the next runnable job (queue.py `claim`): the highest-priority `queued`
/// job whose org has no active job, via `FOR UPDATE SKIP LOCKED`. A lost
/// one-active-per-org race surfaces as a unique violation → `None`, never an
/// error.
///
/// # Errors
/// Propagates a non-unique-violation query error.
/// The server-default org concurrency cap: `ER_ORG_JOB_CAP`, shipping as 1 —
/// the pre-dataset single-writer profile. An org row's `max_concurrent_jobs`
/// overrides it per org; raising the env raises every org that has not set one.
#[must_use]
pub fn org_job_cap() -> i64 {
    std::env::var("ER_ORG_JOB_CAP")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|cap| *cap >= 1)
        .unwrap_or(1)
}

pub async fn claim(client: &Client, default_cap: i64) -> Result<Option<Job>, PgError> {
    // The org cap's COUNT cannot be index-enforced, so claims are serialized
    // across dispatchers with an advisory lock. Session-scoped (the claim is
    // not a transaction of its own): the unlock below runs on either outcome,
    // and a dropped connection releases it anyway. Claims are milliseconds;
    // serializing them is cheap and makes the cap exact.
    client
        .execute(
            "SELECT pg_advisory_lock(hashtext('erserver.claim'), 0)",
            &[],
        )
        .await?;
    let claimed = er_entities::job::update::claim(client, default_cap).await;
    let _ = client
        .execute(
            "SELECT pg_advisory_unlock(hashtext('erserver.claim'), 0)",
            &[],
        )
        .await;
    match claimed {
        Ok(jobs) => Ok(jobs.into_iter().next()),
        // A lost writer-lock race surfaces as a unique violation -> None (the
        // per-dataset partial unique is the database-level backstop).
        Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Record a terminal/next state on a job (`running`, `succeeded`, `failed`,
/// `canceled`), stamping `finished_at` for terminal states.
///
/// # Errors
/// Propagates the update error.
pub async fn mark(client: &impl GenericClient, job_id: &str, state: &str) -> Result<(), PgError> {
    er_entities::job::update::mark(client, state, job_id).await?;
    Ok(())
}

/// Enqueue a fresh planning attempt for a failed/canceled job. The terminal
/// row and its accepted graph stay historical; the new job is planned by the
/// current dispatcher. Returns the replacement id iff the terminal row was resumable.
///
/// # Errors
/// Propagates the read or enqueue error.
pub async fn resume_job(
    client: &impl GenericClient,
    org_id: &str,
    job_id: &str,
) -> Result<Option<String>, PgError> {
    let Some(job) = er_entities::job::read::by_id(client, org_id, job_id)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    if !matches!(job.state.as_str(), "failed" | "canceled") {
        return Ok(None);
    }
    let replacement = enqueue(
        client,
        &job.org_id,
        job.dataset_id.as_deref(),
        &job.kind,
        job.priority,
        None,
        Some(&job.params),
        Provenance::actor(job.created_by.as_deref().unwrap_or("operator")),
    )
    .await?;
    Ok(Some(replacement.id))
}

/// One job by id scoped to an org (`None` if absent / another org's).
///
/// # Errors
/// Propagates the query error.
pub async fn get_job(client: &Client, org_id: &str, job_id: &str) -> Result<Option<Job>, PgError> {
    Ok(er_entities::job::read::by_id(client, org_id, job_id)
        .await?
        .into_iter()
        .next())
}

/// The cross-org queue view for the operator console (`queue.py`
/// `list_jobs_all`): optionally filtered by `org` and/or `state`, newest first.
///
/// # Errors
/// Propagates the query error.
pub async fn list_jobs_all(
    client: &Client,
    org_id: Option<&str>,
    state: Option<&str>,
    limit: i64,
) -> Result<Vec<Job>, PgError> {
    er_entities::job::read::list(client, org_id, None, state, limit.clamp(1, 200)).await
}

/// Merge DuckDB resource knobs into an org's `env` (`queue.py` `merge_org_env`):
/// `UPDATE orgs SET env = env || $2`.
///
/// # Errors
/// Propagates the update error.
/// Converge the `default` dataset for every org that lacks one — the same
/// pass `ensure_schema` runs at boot, callable after minting orgs below the
/// HTTP layer (`upsert_org_byo`), which deliberately does not converge so the
/// sweep's own tests keep an unconverged org to exercise.
/// Stamp orphan rows with their org's `default` dataset — the body fixup
/// `0004` applies once at boot, exposed so the sweep's own test can drive it
/// directly. Idempotent: only NULL rows are touched.
///
/// # Errors
/// Propagates the update error.
pub async fn backfill_dataset_ids(client: &mut Client) -> Result<(), SchemaError> {
    let tx = client.transaction().await?;
    crate::fixups::backfill_dataset_ids(&tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn converge_default_datasets(client: &mut Client) -> Result<(), SchemaError> {
    crate::fixups::ensure_default_datasets(client).await
}

/// The credential-shaped-key predicate every org/dataset env write runs
/// first. Returns the matched suffix — the reason — when `key` names
/// credential material.
///
/// An org (or dataset) row is projected into job params and travels further
/// than process env does, so nothing credential-shaped persists there, ever:
/// S3 credentials are host-level (`ER_LAKE_S3_*` process env, or the pod's
/// own identity), never per-org. The suffixes are matched case-insensitively
/// and cover the AWS pair (`AWS_ACCESS_KEY_ID` via `_KEY_ID`,
/// `AWS_SECRET_ACCESS_KEY` via `_ACCESS_KEY`) as well as the generic shapes.
#[must_use]
pub fn credential_key_shape(key: &str) -> Option<&'static str> {
    const SHAPES: &[&str] = &[
        "_SECRET",
        "_ACCESS_KEY",
        "_KEY_ID",
        "_TOKEN",
        // No underscore: `PGPASSWORD` is a real name an operator would reach
        // for, and no legitimate `ER_*` key ends this way.
        "PASSWORD",
        "_PRIVATE_KEY",
    ];
    let upper = key.to_ascii_uppercase();
    SHAPES.iter().find(|s| upper.ends_with(*s)).copied()
}

/// An org/dataset env write refused before it reached the database.
#[derive(Debug, thiserror::Error)]
pub enum EnvWriteError {
    /// The env carried a credential-shaped key; the write never reached the
    /// database. Display names the key and the matched shape — no values.
    #[error(
        "env key {0:?} is credential-shaped: org and dataset rows are projected into job \
         params and travel further than process env, so credentials live in the host \
         environment (e.g. ER_LAKE_S3_* process env or the pod identity), never here"
    )]
    CredentialKey(String),
    /// The database write itself failed.
    #[error(transparent)]
    Pg(#[from] PgError),
}

/// Refuse a credential-shaped key in an env blob about to be persisted.
///
/// # Errors
/// [`EnvWriteError::CredentialKey`] naming the first offending key.
fn refuse_credential_keys(env: &serde_json::Value) -> Result<(), EnvWriteError> {
    if let Some(map) = env.as_object() {
        for key in map.keys() {
            if credential_key_shape(key).is_some() {
                return Err(EnvWriteError::CredentialKey(key.clone()));
            }
        }
    }
    Ok(())
}

pub async fn merge_org_env(
    client: &impl tokio_postgres::GenericClient,
    org: &str,
    updates: &serde_json::Value,
) -> Result<(), EnvWriteError> {
    refuse_credential_keys(updates)?;
    er_entities::org::update::merge_env(client, updates, org).await?;
    Ok(())
}

/// An org's jobs, newest first.
///
/// # Errors
/// Propagates the query error.
pub async fn list_jobs(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
) -> Result<Vec<Job>, PgError> {
    // Newest first, all of the org's jobs (no page cap on the per-org view).
    er_entities::job::read::list(client, Some(org_id), None, None, i64::MAX).await
}

/// SHA-256 hex of `secret` — the exact at-rest key representation (`auth.py`
/// `_hash`): the UTF-8 bytes of the secret substring ONLY (no prefix, no salt),
/// lowercase hex. Never argon2 — matching the Python contract verbatim.
#[must_use]
pub fn hash_secret(secret: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(secret.as_bytes());
    hex::encode(digest)
}

/// Generate random bytes and encode them as an unpadded URL-safe credential.
pub(crate) fn random_token(bytes: usize) -> String {
    use base64::Engine as _;
    use rand::Rng;
    let mut buf = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buf);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf)
}

/// Mint an API key for an org (`auth.py` `issue_key`): a lowercased-ULID
/// `key_id`, a random url-safe `secret`, and the plaintext token
/// `erk_{key_id}_{secret}` returned to the caller ONCE. Only the SHA-256 hash of
/// the secret is stored. `role` must already be one of admin/steward/viewer (the
/// table CHECK enforces it too). The org must exist (FK).
///
/// # Errors
/// Propagates the insert error (incl. the FK violation / role CHECK violation).
pub async fn issue_key(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    role: &str,
) -> Result<(String, String), PgError> {
    let key_id = er_ids::new_v7();
    // 24 random bytes, hex-encoded: url-safe and free of '_', so the token
    // survives the Python `credential.split("_", 2)` decode unambiguously.
    let secret = {
        use rand::Rng;
        let mut buf = [0u8; 24];
        rand::rng().fill_bytes(&mut buf);
        hex::encode(buf)
    };
    let key_hash = hash_secret(&secret);
    er_entities::api_key::create::issue(client, &key_id, org_id, role, &key_hash).await?;
    let full_key = format!("erk_{key_id}_{secret}");
    Ok((key_id, full_key))
}

/// Revoke a key, scoped to its org and idempotent (`auth.py` `revoke_key`):
/// returns `true` only if this call flipped a live key to revoked. A second
/// revoke, or a `key_id` belonging to another org, returns `false`.
///
/// # Errors
/// Propagates the update error.
pub async fn revoke_key(client: &Client, key_id: &str, org_id: &str) -> Result<bool, PgError> {
    let n = er_entities::api_key::update::revoke(client, key_id, org_id).await?;
    Ok(n == 1)
}

/// Revoke every live key of an org (#544's org purge); the count revoked.
///
/// # Errors
/// Propagates the update error.
pub async fn revoke_all_keys(client: &Client, org_id: &str) -> Result<u64, PgError> {
    er_entities::api_key::update::revoke_all_for_org(client, org_id).await
}

/// Resolve a live (non-revoked) key by id, returning `(org, role, key_hash)`
/// (`auth.py` `authenticate` lookup). The caller SHA-256s the presented secret
/// and constant-time-compares it against `key_hash`.
///
/// # Errors
/// Propagates the query error.
pub async fn lookup_key(
    client: &Client,
    key_id: &str,
) -> Result<Option<(String, String, String)>, PgError> {
    Ok(er_entities::api_key::read::live_by_id(client, key_id)
        .await?
        .into_iter()
        .next()
        .map(|k| (k.org_id, k.role, k.key_hash)))
}

/// A row of the operator org listing (`queue.py` `list_orgs`). `created_at` is
/// rendered to text in SQL so the port stays free of a timestamp-type feature.
pub struct OrgSummary {
    pub id: String,
    pub name: String,
    pub state: String,
    pub active_config_version: Option<i64>,
    pub created_at: String,
}

/// An org's detail view (`queue.py` `org_record`). `env` is the raw settings map
/// the handler projects `resources` out of.
pub struct OrgDetail {
    /// A Postgres-mode tenant's catalog-role password (#1815), filled by the
    /// single-row loaders (`get_org`, `get_org_by_id`) and NEVER part of
    /// `env`: [`OrgDetail::lake_env`] merges it in memory where a lake is
    /// opened. `None` for a file catalog or a BYO catalog. Not serialized, not
    /// `Debug`.
    pub catalog_password: Option<String>,
    pub id: String,
    pub name: String,
    pub state: String,
    pub active_config_version: Option<i64>,
    pub drop_root: Option<String>,
    pub env: serde_json::Value,
    /// The auto-ingest bucket, when the tenant has opted in (E9c). `None` on
    /// every tenant that has not, which is the default: the poller reads
    /// nothing from a tenant who never pointed it at a bucket.
    pub s3_ingest_bucket: Option<String>,
    pub s3_ingest_prefix: Option<String>,
    /// The record allowance (#518); `None` is unlimited.
    pub record_allowance: Option<i64>,
    /// The plan (#1619): `Some("free")` holds the allowance exactly, with no
    /// soft buffer; `None` is an operator-set allowance, or none.
    pub plan: Option<String>,
}

impl From<er_entities::org::Org> for OrgDetail {
    fn from(o: er_entities::org::Org) -> Self {
        Self {
            catalog_password: None,
            id: o.id,
            name: o.name,
            state: o.state,
            active_config_version: o.active_config_version,
            drop_root: o.drop_root,
            env: o.env,
            s3_ingest_bucket: o.s3_ingest_bucket,
            s3_ingest_prefix: o.s3_ingest_prefix,
            record_allowance: o.record_allowance,
            plan: o.plan,
        }
    }
}

/// Set or clear an org's record allowance and, with it, its plan: the free
/// plan with its allowance, or an operator allowance with no plan. One
/// statement, so the two never disagree. `true` iff the org exists.
///
/// # Errors
/// Propagates the update error.
pub async fn set_record_allowance(
    client: &Client,
    org: &str,
    allowance: Option<i64>,
    plan: Option<&str>,
) -> Result<bool, PgError> {
    er_entities::org::update::set_record_allowance(client, allowance, plan, org).await?;
    Ok(get_org(client, org).await?.is_some())
}

/// An org's AI switch as every AI path reads it (#1613): the stored choice, or
/// the deployment default when the org has never chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiSettings {
    /// Whether any AI path may run for the org. Outranks every dataset's
    /// review policy.
    pub enabled: bool,
    /// The model the org chose; `None` inherits the deployment default.
    pub model: Option<String>,
    /// Whether the org brought its own key (the web app seals it).
    pub own_key: bool,
    /// Whether the org has ever chosen, as opposed to inheriting.
    pub configured: bool,
    pub updated_by: Option<String>,
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl AiSettings {
    /// What an org that has never chosen inherits: the switch ON, the
    /// deployment's model, the deployment's key. ON because nothing acts on a
    /// dataset until its own review policy says so, and the interactive
    /// surfaces have always defaulted on wherever the deployment holds a key —
    /// a deployment without one runs nothing either way.
    #[must_use]
    pub fn inherited() -> Self {
        Self {
            enabled: true,
            model: None,
            own_key: false,
            configured: false,
            updated_by: None,
            updated_at: None,
        }
    }
}

impl From<er_entities::org_ai_setting::OrgAiSetting> for AiSettings {
    fn from(row: er_entities::org_ai_setting::OrgAiSetting) -> Self {
        Self {
            enabled: row.enabled,
            model: row.model,
            own_key: row.own_key,
            configured: true,
            updated_by: Some(row.updated_by),
            updated_at: Some(row.updated_at),
        }
    }
}

/// The org's AI settings, inherited when it has never chosen.
///
/// # Errors
/// Propagates the read error.
pub async fn ai_settings(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
) -> Result<AiSettings, PgError> {
    Ok(er_entities::org_ai_setting::read::get(client, org_id)
        .await?
        .into_iter()
        .next()
        .map_or_else(AiSettings::inherited, AiSettings::from))
}

/// Replace the org's AI settings; the first write creates the row.
///
/// # Errors
/// Propagates the write error.
pub async fn put_ai_settings(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    enabled: bool,
    model: Option<&str>,
    own_key: bool,
    actor: &str,
) -> Result<AiSettings, PgError> {
    let rows = er_entities::org_ai_setting::create::upsert(
        client,
        &er_ids::new_v7(),
        org_id,
        enabled,
        model,
        own_key,
        actor,
    )
    .await?;
    Ok(rows
        .into_iter()
        .next()
        .map_or_else(AiSettings::inherited, AiSettings::from))
}

/// Upsert a bring-your-own-config org (`queue.py` `ensure_org`, the create-org
/// BYO path): insert `active`, or on replay refresh `config_path`/`env`/
/// `drop_root` while leaving `state` intact. `env` binds straight to the jsonb
/// column (tokio-postgres `with-serde_json-1`).
///
/// # Errors
/// Propagates the insert error.
pub async fn upsert_org_byo(
    client: &Client,
    name: &str,
    config_path: &str,
    env: &serde_json::Value,
    drop_root: Option<&str>,
    s3_ingest_bucket: Option<&str>,
    s3_ingest_prefix: Option<&str>,
) -> Result<(), EnvWriteError> {
    refuse_credential_keys(env)?;
    er_entities::org::create::upsert_byo(
        client,
        &er_ids::new_v7(),
        name,
        config_path,
        env,
        drop_root,
        s3_ingest_bucket,
        s3_ingest_prefix,
    )
    .await?;
    Ok(())
}

/// Reserve the control-plane row for a new workspace without overwriting an
/// existing tenant. The caller commits this alongside the provisioning job.
pub(crate) async fn reserve_provisioning_org(
    client: &impl tokio_postgres::GenericClient,
    id: &str,
    plan: &crate::provision::Plan,
) -> Result<bool, EnvWriteError> {
    let env = plan.env_json();
    refuse_credential_keys(&env)?;
    let n = er_entities::org::create::for_provision(
        client,
        id,
        &plan.org,
        &plan.config_path.to_string_lossy(),
        &env,
        &plan.drop_root.to_string_lossy(),
    )
    .await?;
    Ok(n == 1)
}

/// Whether an org exists (for the org-or-404 precheck).
///
/// # Errors
/// Propagates the query error.
pub async fn org_exists(
    client: &impl tokio_postgres::GenericClient,
    name: &str,
) -> Result<bool, PgError> {
    Ok(!er_entities::org::read::by_name(client, name)
        .await?
        .is_empty())
}

/// All orgs, name-ordered (`queue.py` `list_orgs`).
///
/// # Errors
/// Propagates the query error.
pub async fn list_orgs(client: &Client) -> Result<Vec<OrgSummary>, PgError> {
    Ok(er_entities::org::read::list(client)
        .await?
        .into_iter()
        .map(|o| OrgSummary {
            id: o.id,
            name: o.name,
            state: o.state,
            active_config_version: o.active_config_version,
            created_at: ts(&o.created_at),
        })
        .collect())
}

/// One org's detail (`queue.py` `org_record`), `None` if absent. `env` is read
/// as text and reparsed to JSON.
///
/// # Errors
/// Propagates the query error.
pub async fn get_org(client: &Client, name: &str) -> Result<Option<OrgDetail>, PgError> {
    let org = er_entities::org::read::by_name(client, name)
        .await?
        .into_iter()
        .next()
        .map(OrgDetail::from);
    with_org_password(client, org).await
}

/// The tenant catalog role's password for an env whose `ER_LAKE_CATALOG` is a
/// `postgres:` catalog naming that role (#1815); `None` otherwise — a file
/// catalog, a BYO catalog with its own credential, or a role this org does not
/// own. The one caller of `tenant_catalog_role::read::by_org`.
///
/// # Errors
/// Propagates the read.
pub async fn catalog_password(
    client: &Client,
    org_id: &str,
    env: &serde_json::Value,
) -> Result<Option<String>, PgError> {
    let Some(role) = env
        .get("ER_LAKE_CATALOG")
        .and_then(serde_json::Value::as_str)
        .and_then(crate::provision::catalog_role)
    else {
        return Ok(None);
    };
    Ok(
        er_entities::tenant_catalog_role::read::by_org(client, org_id)
            .await?
            .into_iter()
            .next()
            .filter(|row| row.role_name == role)
            .map(|row| row.password),
    )
}

async fn with_org_password(
    client: &Client,
    org: Option<OrgDetail>,
) -> Result<Option<OrgDetail>, PgError> {
    let Some(mut org) = org else { return Ok(None) };
    org.catalog_password = catalog_password(client, &org.id, &org.env).await?;
    Ok(Some(org))
}

async fn with_dataset_password(
    client: &Client,
    dataset: Option<DatasetDetail>,
) -> Result<Option<DatasetDetail>, PgError> {
    let Some(mut dataset) = dataset else {
        return Ok(None);
    };
    dataset.catalog_password = catalog_password(client, &dataset.org_id, &dataset.env).await?;
    Ok(Some(dataset))
}

impl OrgDetail {
    /// The env a lake is OPENED with: `env`, with the catalog-role password
    /// merged into `ER_LAKE_CATALOG` in memory (#1815). Hand it to a lake
    /// opener and nothing else; never store it.
    #[must_use]
    pub fn lake_env(&self) -> serde_json::Value {
        crate::provision::lake_env_with_password(&self.env, self.catalog_password.as_deref())
    }
}

impl DatasetDetail {
    /// As [`OrgDetail::lake_env`].
    #[must_use]
    pub fn lake_env(&self) -> serde_json::Value {
        crate::provision::lake_env_with_password(&self.env, self.catalog_password.as_deref())
    }
}

/// An org's id by its unique name (the routing handle) — the one-expression
/// resolver tests and operator tools use before calling the org_id-keyed
/// wrappers.
///
/// # Errors
/// Propagates the query error.
pub async fn org_id_by_name(client: &Client, name: &str) -> Result<Option<String>, PgError> {
    Ok(er_entities::org::read::by_name(client, name)
        .await?
        .into_iter()
        .next()
        .map(|o| o.id))
}

/// One org's detail by its id (the dispatcher's and key-auth's lookup once
/// child rows carry only `org_id`).
///
/// # Errors
/// Propagates the query error.
pub async fn get_org_by_id(client: &Client, org_id: &str) -> Result<Option<OrgDetail>, PgError> {
    let org = er_entities::org::read::by_id(client, org_id)
        .await?
        .into_iter()
        .next()
        .map(OrgDetail::from);
    with_org_password(client, org).await
}

/// Transition an org's `state` only from `expected` (`queue.py` `set_org_state`):
/// returns `true` iff a row changed. A no-op (wrong current state) returns
/// `false`, which the handler maps to 409.
///
/// # Errors
/// Propagates the update error.
pub async fn set_org_state(
    client: &impl tokio_postgres::GenericClient,
    name: &str,
    new_state: &str,
    expected: &str,
) -> Result<bool, PgError> {
    let n = er_entities::org::update::set_state(client, new_state, name, expected).await?;
    Ok(n == 1)
}

/// A dataset's detail view: one resolution domain of a tenant. `env` is the
/// raw lake settings map, handed to the engine verbatim and never echoed to
/// tenants by the handlers.
#[derive(Clone)]
pub struct DatasetDetail {
    /// As [`OrgDetail::catalog_password`]: filled by `get_dataset`,
    /// `get_dataset_by_id` and `list_datasets`, merged in memory by
    /// [`DatasetDetail::lake_env`].
    pub catalog_password: Option<String>,
    pub id: String,
    pub org_id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub entity_type: String,
    pub config_path: String,
    pub env: serde_json::Value,
    pub drop_root: Option<String>,
    pub s3_ingest_bucket: Option<String>,
    pub s3_ingest_prefix: Option<String>,
    pub active_config_version: Option<i64>,
    pub state: String,
    /// The founder tour's sample (#1787): its records count against the
    /// allowance only past `crate::SAMPLE_RECORDS`, org-wide.
    pub sample: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl From<er_entities::dataset::Dataset> for DatasetDetail {
    fn from(d: er_entities::dataset::Dataset) -> Self {
        Self {
            catalog_password: None,
            id: d.id,
            org_id: d.org_id,
            name: d.name,
            display_name: d.display_name,
            entity_type: d.entity_type,
            config_path: d.config_path,
            env: d.env,
            drop_root: d.drop_root,
            s3_ingest_bucket: d.s3_ingest_bucket,
            s3_ingest_prefix: d.s3_ingest_prefix,
            active_config_version: d.active_config_version,
            state: d.state,
            sample: d.sample == Some(true),
            created_at: ts(&d.created_at),
            updated_at: ts(&d.updated_at),
        }
    }
}

/// Flag a just-created dataset as the founder tour's sample (#1787). The
/// caller has created the row itself and holds the operator token; nothing
/// unsets the flag. `false` when no row of that id is in that org.
///
/// # Errors
/// Propagates the query error.
pub async fn mark_sample(
    client: &impl tokio_postgres::GenericClient,
    id: &str,
    org_id: &str,
) -> Result<bool, PgError> {
    Ok(er_entities::dataset::update::mark_sample(client, id, org_id).await? == 1)
}

/// An org's datasets, name-ordered.
///
/// # Errors
/// Propagates the query error.
pub async fn list_datasets(client: &Client, org_id: &str) -> Result<Vec<DatasetDetail>, PgError> {
    let mut datasets: Vec<DatasetDetail> = er_entities::dataset::read::list_for_org(client, org_id)
        .await?
        .into_iter()
        .map(DatasetDetail::from)
        .collect();
    // Every dataset of an org shares its catalog role (#1815), so one read
    // serves the whole list. Without it a caller that opens each listed
    // dataset's lake — the org's usage count, the org purge — opened nothing.
    if datasets.iter().any(|d| {
        d.env
            .get("ER_LAKE_CATALOG")
            .and_then(serde_json::Value::as_str)
            .and_then(crate::provision::catalog_role)
            .is_some()
    }) && let Some(row) = er_entities::tenant_catalog_role::read::by_org(client, org_id)
        .await?
        .into_iter()
        .next()
    {
        for dataset in &mut datasets {
            let role = dataset
                .env
                .get("ER_LAKE_CATALOG")
                .and_then(serde_json::Value::as_str)
                .and_then(crate::provision::catalog_role);
            if role.as_deref() == Some(row.role_name.as_str()) {
                dataset.catalog_password = Some(row.password.clone());
            }
        }
    }
    Ok(datasets)
}

/// One dataset by its org and name (the dataset-or-404 lookup), `None` if
/// absent.
///
/// # Errors
/// Propagates the query error.
pub async fn get_dataset(
    client: &Client,
    org_id: &str,
    name: &str,
) -> Result<Option<DatasetDetail>, PgError> {
    let dataset = er_entities::dataset::read::by_org_and_name(client, org_id, name)
        .await?
        .into_iter()
        .next()
        .map(DatasetDetail::from);
    with_dataset_password(client, dataset).await
}

/// The org's `default` dataset id, `None` until the convergence sweep has
/// seen the org (a freshly created org meets it at the next boot, or inline
/// at creation). The id every org-scoped write stamps its rows with until the
/// dataset-scoped routes thread a chosen dataset instead.
///
/// # Errors
/// Propagates the query error.
pub async fn default_dataset_id(client: &Client, org_id: &str) -> Result<Option<String>, PgError> {
    Ok(
        er_entities::dataset::read::by_org_and_name(client, org_id, "default")
            .await?
            .into_iter()
            .next()
            .map(|d| d.id),
    )
}

/// Merge a settings patch into every dataset env of one org — the fan-out for
/// org-level knobs (DuckDB resources, a lexicon path) now that runs read the
/// DATASET env. The convergence sweep deliberately never rewrites an existing
/// dataset, so explicit mutations propagate here instead.
///
/// # Errors
/// Propagates the update error.
pub async fn merge_dataset_envs(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    patch: &serde_json::Value,
) -> Result<(), EnvWriteError> {
    refuse_credential_keys(patch)?;
    er_entities::dataset::update::merge_env(client, patch, org_id).await?;
    Ok(())
}

/// One dataset by its id — the dispatcher's lookup from a claimed job.
///
/// # Errors
/// Propagates the query error.
/// The lake env and delivery root one job runs against: its DATASET's when it
/// names one — each dataset is its own lake — and the org's for org-level
/// kinds (provision) and pre-dataset rows.
///
/// `Ok(None)` means the job names a dataset id that no longer exists, which is
/// a job failure rather than a fallback: silently running an org-level lake
/// for a deleted dataset would write the wrong tenant's data.
///
/// Shared by the in-process dispatcher and the attempt channel's work order,
/// because a pod resolving the ORG's env for a dataset job would open the
/// wrong lake — invisible until a second dataset exists.
///
/// # Errors
/// Propagates the dataset/org read.
pub async fn lake_env_for_job(
    client: &Client,
    org: &OrgDetail,
    dataset_id: Option<&str>,
) -> Result<Option<(serde_json::Value, Option<String>)>, PgError> {
    match dataset_id {
        // The dataset ROW's entity type rides in the env as ER_ENTITY_TYPE
        // (#1371). The export and profile tasks read it from there, and nothing
        // else ever wrote it, so an account dataset exported the person golden
        // schema and profiled the person relations. The row is authoritative: it
        // is fixed at creation, and publish refuses a config that disagrees.
        Some(id) => Ok(get_dataset_by_id(client, id).await?.map(|ds| {
            // The catalog-role password, merged in memory (#1815): this env is
            // the work order's, which a pod opens the lake with.
            let mut env = ds.lake_env();
            if let Some(map) = env.as_object_mut() {
                map.insert(
                    "ER_ENTITY_TYPE".to_string(),
                    serde_json::Value::String(ds.entity_type.clone()),
                );
            }
            (env, ds.drop_root)
        })),
        None => Ok(Some((org.lake_env(), org.drop_root.clone()))),
    }
}

pub async fn get_dataset_by_id(
    client: &Client,
    id: &str,
) -> Result<Option<DatasetDetail>, PgError> {
    let dataset = er_entities::dataset::read::by_id(client, id)
        .await?
        .into_iter()
        .next()
        .map(DatasetDetail::from);
    with_dataset_password(client, dataset).await
}

/// Insert a bring-your-own-config dataset, `active`. Returns `false` when a
/// dataset of that name already exists (the insert is `ON CONFLICT DO
/// NOTHING`), which the handler maps to 409 — a dataset's shape is not
/// silently refreshed the way an org replay is, because its lake location must
/// never move under it.
///
/// # Errors
/// Propagates the insert error.
#[allow(clippy::too_many_arguments)] // mirrors the entity's column list, like upsert_org_byo
pub async fn create_dataset_byo(
    client: &Client,
    org_id: &str,
    name: &str,
    display_name: Option<&str>,
    entity_type: &str,
    config_path: &str,
    env: &serde_json::Value,
    drop_root: Option<&str>,
    s3_ingest_bucket: Option<&str>,
    s3_ingest_prefix: Option<&str>,
) -> Result<bool, EnvWriteError> {
    refuse_credential_keys(env)?;
    let n = er_entities::dataset::create::ensure(
        client,
        &er_ids::new_v7(),
        org_id,
        name,
        display_name,
        entity_type,
        config_path,
        env,
        drop_root,
        s3_ingest_bucket,
        s3_ingest_prefix,
        None,
        "active",
    )
    .await?;
    Ok(n == 1)
}

/// Transition a dataset's `state` only from `expected`: returns `true` iff a
/// row changed; `false` (wrong current state) maps to 409.
///
/// # Errors
/// Propagates the update error.
pub async fn set_dataset_state(
    client: &impl GenericClient,
    org_id: &str,
    name: &str,
    new_state: &str,
    expected: &str,
) -> Result<bool, PgError> {
    let n =
        er_entities::dataset::update::set_state(client, new_state, org_id, name, expected).await?;
    Ok(n == 1)
}

/// Set the human label and report whether the dataset row existed.
///
/// # Errors
/// Propagates the update error.
pub async fn set_dataset_display_name(
    client: &impl GenericClient,
    org_id: &str,
    name: &str,
    display_name: Option<&str>,
) -> Result<bool, PgError> {
    let count =
        er_entities::dataset::update::set_display_name(client, display_name, org_id, name).await?;
    Ok(count == 1)
}

/// A config-version list row (`configsvc.py` list — no `yaml` body).
pub struct ConfigVersionRow {
    pub version: i64,
    pub config_hash: String,
    pub state: String,
    pub tier: Option<String>,
    pub created_by: String,
    pub created_at: String,
    pub published_at: Option<String>,
}

/// A config-version detail (adds the `yaml` body).
pub struct ConfigVersionDetail {
    pub version: i64,
    pub yaml: String,
    pub config_hash: String,
    pub state: String,
    pub tier: Option<String>,
    pub created_by: String,
    pub created_at: String,
    pub published_at: Option<String>,
}

/// Insert a draft and return its new dataset-scoped version. Concurrent inserts
/// retry allocation under the unique constraint on (dataset, version).
///
/// # Errors
/// Propagates the query/insert error.
pub async fn create_config_version(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    yaml: &str,
    config_hash: &str,
    created_by: &str,
) -> Result<i64, PgError> {
    insert_config_version(
        client,
        org_id,
        dataset_id,
        yaml,
        config_hash,
        created_by,
        None,
    )
    .await
}

/// A READ COMMITTED retry gets a fresh view of the version allocated by another writer.
pub(crate) async fn insert_config_version(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    yaml: &str,
    config_hash: &str,
    created_by: &str,
    source_fingerprint: Option<&str>,
) -> Result<i64, PgError> {
    let id = er_ids::new_v7();
    loop {
        let rows = er_entities::config_version::create::draft(
            client,
            &id,
            org_id,
            dataset_id,
            yaml,
            config_hash,
            created_by,
            source_fingerprint,
        )
        .await?;
        if let Some(row) = rows.into_iter().next() {
            return Ok(row.version);
        }
    }
}

/// An org's config versions, newest first (`configsvc.py` list; no `yaml`).
///
/// # Errors
/// Propagates the query error.
pub async fn list_config_versions(
    client: &Client,
    dataset_id: &str,
) -> Result<Vec<ConfigVersionRow>, PgError> {
    Ok(er_entities::config_version::read::list(client, dataset_id)
        .await?
        .into_iter()
        .map(|v| ConfigVersionRow {
            version: v.version,
            config_hash: v.config_hash,
            state: v.state,
            tier: v.tier,
            created_by: v.created_by,
            created_at: ts(&v.created_at),
            published_at: v.published_at.as_ref().map(ts),
        })
        .collect())
}

/// One config version (with `yaml`), `None` if absent.
///
/// # Errors
/// Propagates the query error.
pub async fn get_config_version(
    client: &Client,
    dataset_id: &str,
    version: i64,
) -> Result<Option<ConfigVersionDetail>, PgError> {
    Ok(
        er_entities::config_version::read::by_version(client, dataset_id, version)
            .await?
            .into_iter()
            .next()
            .map(|v| ConfigVersionDetail {
                version: v.version,
                yaml: v.yaml,
                config_hash: v.config_hash,
                state: v.state,
                tier: v.tier,
                created_by: v.created_by,
                created_at: ts(&v.created_at),
                published_at: v.published_at.as_ref().map(ts),
            }),
    )
}

/// Stage a steward action for the dispatcher to drain when the org's writer
/// lock goes quiet (`steward.py` `stage_action`); returns its `action_id`.
///
/// # Errors
/// Propagates the insert error.
pub async fn stage_action(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    action: &serde_json::Value,
    created_by: &str,
) -> Result<String, PgError> {
    let action_id = er_ids::new_v7();
    er_entities::staged_steward_action::create::stage(
        client, &action_id, org_id, dataset_id, action, created_by,
    )
    .await?;
    Ok(action_id)
}

/// An org's pending steward actions, oldest first (`steward.py` `drain_org`'s
/// read): `(action_id, action)` for the dispatcher to apply to the lake.
///
/// # Errors
/// Propagates the query error.
pub async fn pending_actions(
    client: &Client,
    dataset_id: &str,
) -> Result<Vec<PendingAction>, PgError> {
    Ok(
        er_entities::staged_steward_action::read::pending(client, dataset_id)
            .await?
            .into_iter()
            .map(|a| PendingAction {
                id: a.id,
                action: a.action,
                created_by: a.created_by,
            })
            .collect(),
    )
}

/// One drained steward action, with the principal that staged it.
///
/// `created_by` is carried rather than dropped because a resolution becomes a
/// training label (E10b-2) and a label has to say WHO decided — the same reason
/// D7 forwards the end-user identity at all. Without it every reviewer label
/// would read as the role rather than the person.
pub struct PendingAction {
    pub id: String,
    pub action: serde_json::Value,
    pub created_by: String,
}

/// Record the training label a steward's review resolution implies, as
/// `origin = 'reviewer'` (E10b-2).
///
/// Upserts on `(org_id, rec_a_key, rec_b_key)`: re-resolving a pair CORRECTS
/// its label instead of stacking a second one, and `created_at` is left out of
/// the update so the row keeps saying when the pair was first judged.
///
/// # Errors
/// Propagates the upsert error.
pub async fn record_reviewer_label(
    client: &Client,
    org_id: &str,
    dataset_id: Option<&str>,
    pair: (&str, &str),
    verdict: &str,
    labeled_by: &str,
) -> Result<(), PgError> {
    // A decision a model made under a dataset's review policy (#1613) is
    // recorded as `llm`, the origin training already excludes — a model must
    // not learn from a model's verdicts — and only where the pair has no label
    // yet, so it can never overwrite a person's. A person's resolution stays
    // `reviewer` and corrects whatever was there, as it always has.
    if crate::ai_review::is_ai_actor(labeled_by) {
        er_entities::pair_label::create::record_if_absent(
            client,
            &er_ids::new_v7(),
            org_id,
            dataset_id,
            pair.0,
            pair.1,
            verdict,
            "llm",
            labeled_by,
            None,
            None,
            None,
        )
        .await?;
        return Ok(());
    }
    er_entities::pair_label::create::record(
        client,
        &er_ids::new_v7(),
        org_id,
        dataset_id,
        pair.0,
        pair.1,
        verdict,
        "reviewer",
        labeled_by,
        None,
        None,
        None,
    )
    .await?;
    Ok(())
}

/// Mark a staged action applied (`steward.py` `drain_org`).
///
/// # Errors
/// Propagates the update error.
pub async fn mark_action_applied(client: &Client, action_id: &str) -> Result<(), PgError> {
    er_entities::staged_steward_action::update::mark_applied(client, action_id).await?;
    Ok(())
}

/// How many steward actions are pending apply for an org (`steward.py`
/// `pending_count`).
///
/// # Errors
/// Propagates the query error.
pub async fn pending_count(client: &Client, dataset_id: &str) -> Result<i64, PgError> {
    // The pending set is small by construction (drained each dispatcher pass),
    // so counting the drain read keeps this on the one declared statement.
    let pending = er_entities::staged_steward_action::read::pending(client, dataset_id).await?;
    Ok(pending.len() as i64)
}

/// Append one audit-ledger row (`auth.py` `audit`): one per authenticated
/// mutation, pairing with the lake's `entity_events`.
///
/// The row carries the **trace id of the request that caused it**, read from
/// the ambient span rather than passed in. That is what makes this ledger
/// joinable to the span store: an auditor's "who changed this record" becomes
/// "and here is every SQL statement that request ran, in order, with timings".
///
/// Reading it ambiently rather than adding a parameter is deliberate. There are
/// 25 call sites, and a second `audit_with` taking the id explicitly would have
/// left the column mostly NULL for as long as the migration took — which reads
/// as "these requests had no trace" rather than "nobody has got to this call
/// site yet". Every one of those sites already runs inside the request span the
/// HTTP layer opened, so all 25 are correct at once and the 26th is correct the
/// day it is written.
///
/// `None` is a normal and permanent answer for callers with no request behind
/// them — the dispatcher's own bookkeeping, a CLI, a test.
///
/// # Errors
/// Propagates the insert error.
pub async fn audit(
    client: &impl tokio_postgres::GenericClient,
    actor: &str,
    org: Option<&str>,
    dataset: Option<&str>,
    action: &str,
    detail: &serde_json::Value,
) -> Result<(), PgError> {
    let trace_id = er_obs::current_trace_id();
    er_entities::audit_log::create::append(
        client,
        actor,
        org,
        dataset,
        action,
        detail,
        trace_id.as_deref(),
    )
    .await?;
    Ok(())
}

/// The audit ledger, newest first (`auth.py` `audit_rows`); `before_id` is the
/// keyset cursor. Optional `org` / `action` filters.
///
/// Returns `trace_id`, which is the whole point of writing it: the column is the
/// JOIN KEY to the span store, and a join key no reader can reach is a column
/// that only looks like attribution. `read/page.sql` has always projected it and
/// the generated `AuditLog` schema has always declared it — this projection was
/// the one layer that dropped it, so the OpenAPI document promised a field the
/// API did not send.
///
/// Null for a row no traced request caused, which is permanent for the
/// dispatcher's own bookkeeping and a CLI. See `er_obs::identity`.
///
/// # Errors
/// Propagates the query error.
/// One audit-ledger entry as the audit feeds serve it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
pub struct AuditEntry {
    pub id: i64,
    /// RFC 3339, microseconds.
    pub at: String,
    pub actor: String,
    pub org: Option<String>,
    pub dataset: Option<String>,
    pub action: String,
    pub detail: serde_json::Value,
    pub trace_id: Option<String>,
}

pub async fn audit_rows(
    client: &Client,
    org: Option<&str>,
    filters: &AuditFilters<'_>,
    before_id: Option<i64>,
    limit: i64,
) -> Result<Vec<AuditEntry>, PgError> {
    let rows = er_entities::audit_log::read::page(
        client,
        org,
        filters.action,
        filters.actor,
        filters.since,
        filters.until,
        before_id,
        limit.clamp(1, 500),
    )
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            AuditEntry {
                id: r.id,
                at: ts(&r.at),
                actor: r.actor,
                org: r.org,
                // Restored alongside the filter work: `page.sql` always
                // projected it and the schema always declared it, but this
                // layer dropped it, so a UI could neither show nor filter by
                // dataset even though the column is populated.
                dataset: r.dataset,
                action: r.action,
                detail: r.detail,
                trace_id: r.trace_id,
            }
        })
        .collect())
}

/// The audit feed's optional filters, bundled so adding one is not a fourth
/// positional `Option<&str>` at every call site.
#[derive(Default)]
pub struct AuditFilters<'a> {
    pub action: Option<&'a str>,
    pub actor: Option<&'a str>,
    /// Inclusive lower bound on `at`, any form `::timestamptz` accepts.
    pub since: Option<&'a str>,
    /// Exclusive upper bound on `at` — half-open, so adjacent windows never
    /// double-count.
    pub until: Option<&'a str>,
}

/// The deployment's audit retention window, in days.
///
/// `ER_AUDIT_RETENTION_DAYS`, default 400 — and FLOOR 400: the infra
/// D-RETENTION decision ("audit-relevant trails retain >= 400 days", a SOC 2
/// evidence-window parameter) is enforced here rather than trusted to every
/// deployment's values file. A smaller value is taken as a misconfiguration,
/// clamped up, and said out loud.
#[must_use]
pub fn audit_retention_days() -> i64 {
    retention_days_from(
        std::env::var("ER_AUDIT_RETENTION_DAYS")
            .ok()
            .and_then(|s| s.parse::<i64>().ok()),
    )
}

/// The clamp, separated from the env read so the decision is testable without
/// process-global state.
#[must_use]
pub fn retention_days_from(configured: Option<i64>) -> i64 {
    const FLOOR: i64 = 400;
    match configured {
        Some(days) if days >= FLOOR => days,
        Some(days) => {
            tracing::warn!(
                configured = days,
                floor = FLOOR,
                "ER_AUDIT_RETENTION_DAYS is below the D-RETENTION compliance floor; using the floor"
            );
            FLOOR
        }
        None => FLOOR,
    }
}

/// One retention pass: retire audit rows and settled webhook-delivery rows
/// older than [`audit_retention_days`], in bounded batches (spec 5.24).
///
/// Returns `(audit_rows, delivery_rows)` removed. One batch per table per
/// call — the sweep converges across ticks rather than holding one long
/// transaction over a year-old backlog.
///
/// # Errors
/// Propagates the first delete error; the caller's tick treats that as
/// non-fatal and retries next pass.
pub async fn purge_expired(client: &Client) -> Result<(u64, u64), PgError> {
    const BATCH: i64 = 10_000;
    let days = audit_retention_days();
    let audit = er_entities::audit_log::delete::purge_expired(client, days, BATCH).await?;
    let deliveries =
        er_entities::webhook_delivery::delete::purge_expired(client, days, BATCH).await?;
    Ok((audit, deliveries))
}

/// A schedule row for the API listing (`schedules.py`).
pub struct ScheduleRow {
    pub id: String,
    pub kind: String,
    pub cron: String,
    pub enabled: bool,
    pub source: String,
    pub last_enqueued_at: Option<String>,
    /// The stored params, whole. What the API serves is the projection
    /// `schedule_params_view` makes of them in `lib.rs`, never this.
    pub params: serde_json::Value,
}

/// Create an API-sourced schedule (`schedules.py` `create`); returns its id.
///
/// # Errors
/// Propagates the insert error.
pub async fn create_schedule(
    client: &Client,
    org_id: &str,
    dataset_id: Option<&str>,
    kind: &str,
    cron: &str,
    params: &serde_json::Value,
) -> Result<String, PgError> {
    let schedule_id = er_ids::new_v7();
    er_entities::schedule::create::create(
        client,
        &schedule_id,
        org_id,
        dataset_id,
        kind,
        params,
        cron,
    )
    .await?;
    Ok(schedule_id)
}

/// An org's schedules, oldest first (`schedules.py` `list_schedules`).
///
/// # Errors
/// Propagates the query error.
pub async fn list_schedules(
    client: &Client,
    dataset_id: &str,
) -> Result<Vec<ScheduleRow>, PgError> {
    Ok(er_entities::schedule::read::list(client, dataset_id)
        .await?
        .into_iter()
        .map(|s| ScheduleRow {
            id: s.id,
            kind: s.kind,
            cron: s.cron,
            enabled: s.enabled,
            source: s.source,
            last_enqueued_at: s.last_enqueued_at.as_ref().map(ts),
            params: s.params,
        })
        .collect())
}

/// Queue a job on behalf of a schedule: the same idempotent upsert as
/// [`enqueue`], but it stamps `schedule_id` and a `scheduler` principal so the
/// run is attributable to the rule that caused it.
///
/// # Errors
/// Propagates the insert/select error.
/// Returns the job and whether THIS call inserted it. The upsert returns the
/// pre-existing row on a repeat key, and that row is indistinguishable from a
/// fresh one by its contents — so the freshly minted id is the signal: if it
/// came back, this call is the one that created the row. The scheduler needs
/// that distinction to avoid counting (and re-stamping) a replayed firing.
#[allow(clippy::too_many_arguments)] // mirrors the statement's parameter list
pub async fn enqueue_scheduled(
    client: &Client,
    org_id: &str,
    dataset_id: Option<&str>,
    kind: &str,
    idempotency_key: &str,
    params: Option<&serde_json::Value>,
    schedule_id: &str,
    trace_context: Option<&str>,
) -> Result<(Job, bool), PgError> {
    let job_id = er_ids::new_v7();
    let jobs = er_entities::job::create::enqueue_scheduled(
        client,
        &job_id,
        org_id,
        dataset_id,
        kind,
        0,
        Some(idempotency_key),
        params,
        schedule_id,
        trace_context,
    )
    .await?;
    let job = jobs
        .into_iter()
        .next()
        .expect("enqueue_scheduled RETURNING yields exactly one row");
    let inserted = job.id == job_id;
    Ok((job, inserted))
}

/// The model-registry name a tenant's starter model is seeded under. One name
/// per tenant is enough until a tenant wants a second model beside it; versions
/// accumulate under this name.
pub const DEFAULT_MODEL_NAME: &str = "default";

/// SHA-256 hex of a model document — the version's identity, taken over the
/// exact bytes the engine will load.
#[must_use]
pub fn model_hash(model_json: &str) -> String {
    hash_secret(model_json)
}

/// Mint the next version of a named matching model.
///
/// # Errors
/// Propagates the insert error (incl. the natural-key unique violation two
/// concurrent creates would race into).
#[allow(clippy::too_many_arguments)]
pub async fn create_model_version(
    client: &Client,
    org_id: &str,
    dataset_id: Option<&str>,
    name: &str,
    entity_type: &str,
    model_json: &str,
    model_version_label: &str,
    tf_snapshot_id: Option<&str>,
    provenance: &serde_json::Value,
    created_by: &str,
) -> Result<er_entities::matching_model::MatchingModel, PgError> {
    let rows = er_entities::matching_model::create::create(
        client,
        &er_ids::new_v7(),
        org_id,
        dataset_id,
        name,
        entity_type,
        model_json,
        &model_hash(model_json),
        model_version_label,
        tf_snapshot_id,
        provenance,
        created_by,
    )
    .await?;
    Ok(rows
        .into_iter()
        .next()
        .expect("create RETURNING yields exactly one row"))
}

/// Every model version a tenant has.
///
/// # Errors
/// Propagates the query error.
pub async fn list_model_versions(
    client: &Client,
    dataset_id: &str,
) -> Result<Vec<er_entities::matching_model::MatchingModel>, PgError> {
    er_entities::matching_model::read::list(client, dataset_id).await
}

/// The tenant's active model version, if it has one.
///
/// # Errors
/// Propagates the query error.
pub async fn active_model_version(
    client: &Client,
    dataset_id: &str,
) -> Result<Option<er_entities::matching_model::MatchingModel>, PgError> {
    Ok(
        er_entities::matching_model::read::active(client, dataset_id)
            .await?
            .into_iter()
            .next(),
    )
}

/// Every active model version for the tenant, one per name — the ensemble a run
/// scores with (E5b). Empty when the tenant has none.
///
/// Distinct from [`active_model_version`], which answers "the" active model and
/// is only well defined while a single name is active. Activation is now unique
/// per `(org, name)` rather than per org, so both can be true at once: a
/// single-model tenant sees the same row through either.
///
/// # Errors
/// Propagates the query error.
pub async fn active_models(
    client: &Client,
    dataset_id: &str,
) -> Result<Vec<er_entities::matching_model::MatchingModel>, PgError> {
    er_entities::matching_model::read::active_all(client, dataset_id).await
}

/// One model version by its natural key.
///
/// # Errors
/// Propagates the query error.
pub async fn model_version(
    client: &Client,
    dataset_id: &str,
    name: &str,
    version: i64,
) -> Result<Option<er_entities::matching_model::MatchingModel>, PgError> {
    Ok(
        er_entities::matching_model::read::by_version(client, dataset_id, name, version)
            .await?
            .into_iter()
            .next(),
    )
}

/// Activate one version, archiving whichever was active, atomically.
///
/// # Errors
/// Propagates the update error.
pub async fn activate_model_version(
    client: &Client,
    dataset_id: &str,
    model_id: &str,
) -> Result<(), PgError> {
    er_entities::matching_model::update::activate(client, model_id, dataset_id).await?;
    Ok(())
}

/// The `source` marking the schedule that a config's `correction_pass.cadence`
/// owns.
pub const CORRECTION_PASS_SOURCE: &str = "config:correction_pass";

/// Reconcile the config-owned correction-pass schedule with a newly published
/// `correction_pass.cadence`: refresh the cron if the row exists, create it if
/// it does not.
///
/// Before this, the cadence was stored in every tenant config and read by
/// nothing — the periodic correction pass it describes never ran. Publishing is
/// the right trigger because the cadence is part of the config document.
///
/// # Errors
/// Propagates the insert/update error.
pub async fn ensure_correction_schedule(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    cadence: &str,
) -> Result<(), PgError> {
    // The cron update is scoped to the dataset whose config declared the
    // cadence; `org_id` below still stamps the row the insert creates.
    let scope = dataset_id.unwrap_or(org_id);
    er_entities::schedule::update::set_config_cron(client, cadence, scope, CORRECTION_PASS_SOURCE)
        .await?;
    er_entities::schedule::create::ensure_config_owned(
        client,
        &er_ids::new_v7(),
        org_id,
        dataset_id,
        "correct",
        cadence,
        CORRECTION_PASS_SOURCE,
    )
    .await?;
    Ok(())
}

/// Every enabled schedule belonging to an active org — the dispatcher's
/// scheduler-tick candidate set, across all tenants.
///
/// # Errors
/// Propagates the query error.
pub async fn due_schedules(
    client: &Client,
) -> Result<Vec<er_entities::schedule::Schedule>, PgError> {
    er_entities::schedule::read::due(client).await
}

/// Advance a schedule's durable cursor through its logical firing minute.
///
/// # Errors
/// Propagates the update error.
pub async fn mark_schedule_enqueued(
    client: &Client,
    schedule_id: &str,
    fired_at: chrono::DateTime<chrono::Utc>,
) -> Result<(), PgError> {
    er_entities::schedule::update::mark_enqueued(client, fired_at, schedule_id).await?;
    Ok(())
}

/// Enable/disable an API-sourced schedule (`schedules.py` `set_enabled`):
/// config/system-owned rows (`source != 'api'`) refuse. `true` iff a row
/// changed.
///
/// # Errors
/// Propagates the update error.
pub async fn set_schedule_enabled(
    client: &Client,
    dataset_id: &str,
    schedule_id: &str,
    enabled: bool,
) -> Result<bool, PgError> {
    let n = er_entities::schedule::update::set_enabled(client, enabled, schedule_id, dataset_id)
        .await?;
    Ok(n == 1)
}

/// Delete a schedule (`schedules.py` `delete`). `true` iff a row was removed.
///
/// # Errors
/// Propagates the delete error.
pub async fn delete_schedule(
    client: &Client,
    dataset_id: &str,
    schedule_id: &str,
) -> Result<bool, PgError> {
    let n = er_entities::schedule::delete::delete(client, dataset_id, schedule_id).await?;
    Ok(n == 1)
}

/// Register an outbound webhook (`webhooks.py` `create`); returns its id. The
/// `secret` is the caller-chosen or generated HMAC signing key stored for
/// delivery-time signatures.
///
/// # Errors
/// Propagates the insert error.
pub async fn create_webhook(
    client: &Client,
    org_id: &str,
    dataset_id: Option<&str>,
    url: &str,
    events: &serde_json::Value,
    secret: &str,
) -> Result<String, PgError> {
    let webhook_id = er_ids::new_v7();
    er_entities::webhook::create::create(
        client,
        &webhook_id,
        org_id,
        dataset_id,
        url,
        events,
        secret,
    )
    .await?;
    Ok(webhook_id)
}

/// An org's active webhooks, oldest first (`webhooks.py` `list`).
///
/// # Errors
/// Propagates the query error.
pub async fn list_webhooks(
    client: &Client,
    org_id: &str,
) -> Result<Vec<er_entities::webhook::WebhookWire>, PgError> {
    Ok(er_entities::webhook::read::list_active(client, org_id)
        .await?
        .iter()
        .map(er_entities::webhook::WebhookWire::from)
        .collect())
}

/// The delivery targets for one event: `(webhook_id, url, secret)` of every
/// active webhook subscribed to `event_type` (its `events` contains the type,
/// or is empty = subscribe-to-all) whose dataset scope admits `dataset_id`.
/// Unlike [`list_webhooks`], this DOES return the secret — it's the HMAC key
/// the delivery signs with.
///
/// `dataset_id` is the dataset the EVENT came from. A subscription scoped to a
/// dataset matches only that dataset's events; an org-wide one matches every
/// event, including those with no dataset at all (`None`, an org-level job),
/// which a scoped subscription never hears.
///
/// # Errors
/// Propagates the query error.
pub async fn webhooks_for_delivery(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    event_type: &str,
) -> Result<Vec<(String, String, String)>, PgError> {
    Ok(
        er_entities::webhook::read::for_delivery(client, org_id, event_type, dataset_id)
            .await?
            .into_iter()
            .map(|w| (w.id, w.url, w.secret))
            .collect(),
    )
}

/// One subscriber's `(url, secret)`, or `None` if it has been deleted.
///
/// Read at DELIVERY time rather than frozen into the queued row, so rotating a
/// secret or correcting a URL takes effect on the next attempt.
///
/// # Errors
/// Propagates the read error.
pub async fn webhook_endpoint(
    client: &Client,
    webhook_id: &str,
) -> Result<Option<(String, String)>, PgError> {
    Ok(er_entities::webhook::read::by_id(client, webhook_id)
        .await?
        .into_iter()
        .next()
        .map(|w| (w.url, w.secret)))
}

/// Retire a webhook (`webhooks.py` `delete`). `true` iff a row changed.
///
/// A SOFT delete. `webhook_deliveries.webhook_id` references `webhooks.id`, so
/// the hard DELETE this replaces could not run at all once a subscription had
/// delivered anything — which is every subscription that ever worked — and the
/// foreign-key violation reached the tenant as an opaque `db: db error`. Every
/// read filters `AND active`, so deactivating is indistinguishable from
/// deletion to the listing, the delivery lookup and the by-id read, while the
/// delivery log stays intact: it is history, and a tenant auditing what was
/// sent to a subscriber they have since removed is the case it exists for.
///
/// # Errors
/// Propagates the update error.
pub async fn delete_webhook(
    client: &Client,
    org_id: &str,
    webhook_id: &str,
) -> Result<bool, PgError> {
    let n = er_entities::webhook::update::deactivate(client, org_id, webhook_id).await?;
    Ok(n == 1)
}

/// A Salesforce connection as the API lists it. Like [`er_entities::webhook::WebhookWire`], a
/// deliberate projection: the `client_secret` is never listed — the one read
/// that returns it is [`salesforce_connection_credential`], which only the
/// work-order resolver calls.
pub struct SalesforceConnectionRow {
    pub id: String,
    pub name: String,
    pub instance_url: String,
    pub auth_kind: String,
    pub api_version: String,
    pub active: bool,
}

/// Register a Salesforce connection; returns its id.
///
/// Writes BOTH rows under one id (#1604): the provider-detail
/// `salesforce_connections` row that holds the credential, and the generic
/// `connections` row that bindings and the connections API read, with the
/// provider's default directions. Pass a transaction to make the pair atomic,
/// as the handler does; a caller passing a bare client that dies between the
/// two leaves a detail row the next boot's [`adopt_salesforce_connections`]
/// completes.
///
/// # Errors
/// Propagates either insert error (incl. the unique violation for a duplicate
/// name, which the handler turns into a 409).
#[allow(clippy::too_many_arguments)] // mirrors the statement's parameter list
pub async fn create_salesforce_connection(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    name: &str,
    instance_url: &str,
    auth_kind: &str,
    client_id: &str,
    client_secret: &str,
    api_version: &str,
) -> Result<String, PgError> {
    let connection_id = er_ids::new_v7();
    er_entities::salesforce_connection::create::create(
        client,
        &connection_id,
        org_id,
        name,
        instance_url,
        auth_kind,
        client_id,
        client_secret,
        api_version,
    )
    .await?;
    let provider = crate::connections::Provider::Salesforce;
    er_entities::connection::create::create(
        client,
        &connection_id,
        org_id,
        name,
        None,
        provider.as_str(),
        &serde_json::json!(provider.supported_directions()),
        &serde_json::json!({}),
        Some(connection_id.as_str()),
        Some("salesforce_connections"),
    )
    .await?;
    Ok(connection_id)
}

/// Register a connection whose provider keeps no detail row (S3); returns
/// its id.
///
/// # Errors
/// Propagates the insert error (incl. the active-name unique violation).
pub async fn create_connection(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    name: &str,
    display_name: Option<&str>,
    provider: crate::connections::Provider,
    directions: &serde_json::Value,
    settings: &serde_json::Value,
) -> Result<String, PgError> {
    let connection_id = er_ids::new_v7();
    er_entities::connection::create::create(
        client,
        &connection_id,
        org_id,
        name,
        display_name,
        provider.as_str(),
        directions,
        settings,
        None,
        None,
    )
    .await?;
    Ok(connection_id)
}

/// An org's active connections, every provider, oldest first.
///
/// # Errors
/// Propagates the query error.
pub async fn list_connections(
    client: &Client,
    org_id: &str,
) -> Result<Vec<er_entities::connection::Connection>, PgError> {
    er_entities::connection::read::list_active(client, org_id).await
}

/// One active connection of `org_id`, `None` when absent, retired or
/// another org's.
///
/// # Errors
/// Propagates the query error.
pub async fn get_connection(
    client: &Client,
    org_id: &str,
    connection_id: &str,
) -> Result<Option<er_entities::connection::Connection>, PgError> {
    Ok(
        er_entities::connection::read::by_id(client, org_id, connection_id)
            .await?
            .into_iter()
            .next(),
    )
}

/// Give every Salesforce connection without a `connections` row one, under
/// its own id — those registered before #1604, and any a previous release
/// registered during a rolling deploy. Idempotent; run at every boot.
/// Returns how many were adopted.
///
/// # Errors
/// Propagates the insert error.
pub async fn adopt_salesforce_connections(
    client: &impl tokio_postgres::GenericClient,
) -> Result<u64, PgError> {
    er_entities::connection::create::adopt_salesforce(client).await
}

/// Why this system will not assume a customer's role with `settings`, or
/// `None` when it may (#1767). First the pure check,
/// [`crate::connections::assume_refusal`]: the id is one this system
/// generated. Then the one that needs every connection: no other connection,
/// in any org and active or retired, holds the same id. A copy can only have
/// come from a caller, and either holder may be the role's rightful owner, so
/// both are refused. Called wherever the connection test, the ingress poll and
/// delivery planning decide to assume.
///
/// # Errors
/// Propagates the count query's error.
pub async fn assume_refusal(
    client: &impl tokio_postgres::GenericClient,
    settings: &crate::connections::S3Settings,
) -> Result<Option<String>, PgError> {
    if let Some(refusal) = crate::connections::assume_refusal(settings) {
        return Ok(Some(refusal));
    }
    if settings.host_identity {
        return Ok(None);
    }
    let holders = er_entities::connection::read::external_id_holders(client, &settings.external_id)
        .await?
        .into_iter()
        .next()
        .and_then(|row| row.holders)
        .unwrap_or(0);
    Ok((holders > 1).then(|| crate::connections::EXTERNAL_ID_SHARED.to_string()))
}

/// What would break if `connection_id` were retired, one sentence each: the
/// dataset bindings that use it (#1605) and any other
/// extract schedules that pull through it, in whichever of the org's datasets
/// they live. Empty means nothing uses it.
///
/// # Errors
/// Propagates either query error.
pub async fn connection_usages(
    client: &Client,
    org_id: &str,
    connection_id: &str,
) -> Result<Vec<String>, PgError> {
    let bindings =
        er_entities::dataset_binding::read::by_connection(client, org_id, connection_id).await?;
    // A binding's own schedule is reported once, as its binding.
    let schedules: Vec<_> =
        er_entities::schedule::read::by_connection(client, org_id, connection_id)
            .await?
            .into_iter()
            .filter(|s| s.source != "binding")
            .collect();
    if schedules.is_empty() && bindings.is_empty() {
        return Ok(Vec::new());
    }
    let names: std::collections::HashMap<String, String> = list_datasets(client, org_id)
        .await?
        .into_iter()
        .map(|d| (d.id, d.name))
        .collect();
    let dataset_name = |id: &str| names.get(id).map_or_else(|| id.to_string(), Clone::clone);
    Ok(bindings
        .iter()
        .map(|b| {
            let role = if b.direction == "ingress" {
                "source"
            } else {
                "destination"
            };
            format!(
                "{role} binding {} on dataset '{}'",
                b.id,
                dataset_name(&b.dataset_id)
            )
        })
        .chain(schedules.iter().map(|s| {
            format!(
                "extract schedule {} on dataset '{}' ({})",
                s.id,
                dataset_name(&s.dataset_id),
                s.cron
            )
        }))
        .collect())
}

/// An org's active connections, oldest first, without the secret.
///
/// # Errors
/// Propagates the query error.
pub async fn list_salesforce_connections(
    client: &Client,
    org_id: &str,
) -> Result<Vec<SalesforceConnectionRow>, PgError> {
    Ok(
        er_entities::salesforce_connection::read::list_active(client, org_id)
            .await?
            .into_iter()
            .map(|c| SalesforceConnectionRow {
                id: c.id,
                name: c.name,
                instance_url: c.instance_url,
                auth_kind: c.auth_kind,
                api_version: c.api_version,
                active: c.active,
            })
            .collect(),
    )
}

/// One active connection WITH its secret — the work-order resolver's read, and
/// nothing else's. Unlike [`list_salesforce_connections`], this returns the
/// credential, because it is what the extract pod authenticates with.
///
/// # Errors
/// Propagates the query error.
pub async fn salesforce_connection_credential(
    client: &Client,
    org_id: &str,
    connection_id: &str,
) -> Result<Option<er_entities::salesforce_connection::SalesforceConnection>, PgError> {
    Ok(
        er_entities::salesforce_connection::read::by_id(client, org_id, connection_id)
            .await?
            .into_iter()
            .next(),
    )
}

/// Retire a connection (soft, like webhooks) — the generic row and, for
/// Salesforce, its provider-detail row, so the credential stops resolving
/// with it. `true` iff either row changed: a detail row a rolling deploy has
/// not adopted yet is still retired by its id.
///
/// # Errors
/// Propagates either update error.
pub async fn delete_connection(
    client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    connection_id: &str,
) -> Result<bool, PgError> {
    let generic =
        er_entities::connection::update::deactivate(client, org_id, connection_id).await?;
    let detail =
        er_entities::salesforce_connection::update::deactivate(client, org_id, connection_id)
            .await?;
    Ok(generic == 1 || detail == 1)
}

/// Mark a version published and point the org at it (`configsvc.py` `publish`
/// DB writes): `config_versions` state/tier/`published_at`, then
/// `orgs.active_config_version`.
///
/// # Errors
/// Propagates either update error.
pub async fn publish_config_version(
    client: &impl tokio_postgres::GenericClient,
    org_name: &str,
    dataset_id: &str,
    version: i64,
    tier: Option<&str>,
    is_default_dataset: bool,
) -> Result<(), PgError> {
    er_entities::config_version::update::publish(client, tier, dataset_id, version).await?;
    // The dataset's pointer is what every dataset-scoped read
    // (`dataset_active_config`, delivery preconditions) consults. The org's is
    // the deprecated mirror the clean-break phase retires, and it mirrors the
    // DEFAULT dataset only: moving it for any other dataset's publish pointed
    // the org — and every org-scoped read — at another dataset's config.
    er_entities::dataset::update::set_active_config(client, version, dataset_id).await?;
    if is_default_dataset {
        er_entities::org::update::set_active_config(client, version, org_name).await?;
    }
    Ok(())
}

// ---- tags (O5) --------------------------------------------------------------

/// The subject kinds a tag can be applied to.
///
/// A closed set checked here rather than a free string, for the reason
/// `webhook.events` was closed in #223: an unconstrained value is accepted and
/// then matches nothing on read, which is a silence nobody can diagnose. A
/// typo'd `entities` would tag something no filter ever looks for.
pub const TAG_SUBJECT_KINDS: [&str; 2] = ["entity", "review"];

/// Whether `kind` is a subject a tag may be applied to.
#[must_use]
pub fn is_tag_subject(kind: &str) -> bool {
    TAG_SUBJECT_KINDS.contains(&kind)
}

/// The names the platform reserves for tags IT writes (`tag.kind = 'system'`):
/// the merge family and the match-corrective actions. A user tag may not take
/// one of these, so a steward's vocabulary can never collide with a tag an
/// automated action is about to write — and a filter naming `merge` always
/// means the system's marks, never someone's homemade label.
pub const RESERVED_TAG_NAMES: [&str; 5] = ["merge", "manual_merge", "unmatch", "link", "split"];

/// Add a label to the tenant's vocabulary. `Ok(None)` means the name is already
/// taken by a live tag.
///
/// The duplicate is detected from the UNIQUE VIOLATION sqlstate rather than by
/// reading first — a read-then-write races two stewards naming the same tag —
/// and by the sqlstate rather than by matching the index name in the message,
/// which is a string a Postgres upgrade is free to change. Same shape as
/// `create_org`'s handling a few hundred lines up.
pub async fn create_tag(
    client: &impl GenericClient,
    org_id: &str,
    name: &str,
    description: Option<&str>,
    apply_min_role: Option<&str>,
    actor: &str,
) -> Result<Option<er_entities::tag::Tag>, PgError> {
    let tag_id = er_ids::new_v7();
    match er_entities::tag::create::create(
        client,
        &tag_id,
        org_id,
        name,
        description,
        "user",
        apply_min_role,
        actor,
    )
    .await
    {
        Ok(rows) => Ok(rows.into_iter().next()),
        Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => Ok(None),
        Err(e) => Err(e),
    }
}

/// A system tag: one of the reserved names, created by the platform itself for
/// an automated action to write with (`kind = 'system'`). Not reachable from
/// the API — a steward cannot mint one, cannot retire one, and cannot apply
/// one by hand, so `merge` on a subject always means the platform put it
/// there. `Ok(None)` means the name is already taken, same as `create_tag`.
///
/// # Errors
/// Propagates the query error.
pub async fn create_system_tag(
    client: &Client,
    org_id: &str,
    name: &str,
    description: Option<&str>,
    actor: &str,
) -> Result<Option<er_entities::tag::Tag>, PgError> {
    let tag_id = er_ids::new_v7();
    match er_entities::tag::create::create(
        client,
        &tag_id,
        org_id,
        name,
        description,
        "system",
        None,
        actor,
    )
    .await
    {
        Ok(rows) => Ok(rows.into_iter().next()),
        Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => Ok(None),
        Err(e) => Err(e),
    }
}

/// One live tag by id, org-scoped — the row the apply and retire guards read.
///
/// # Errors
/// Propagates the query error.
pub async fn tag_by_id(
    client: &Client,
    org_id: &str,
    tag_id: &str,
) -> Result<Option<er_entities::tag::Tag>, PgError> {
    Ok(er_entities::tag::read::by_id(client, org_id, tag_id)
        .await?
        .into_iter()
        .next())
}

/// The tenant's live vocabulary, alphabetical.
///
/// # Errors
/// Propagates the query error.
pub async fn list_tags(
    client: &Client,
    org_id: &str,
) -> Result<Vec<er_entities::tag::Tag>, PgError> {
    er_entities::tag::read::list_active(client, org_id).await
}

/// The live tags on one subject — the chips for an entity or a review.
///
/// # Errors
/// Propagates the query error.
pub async fn tags_for_subject(
    client: &Client,
    org_id: &str,
    subject_type: &str,
    subject_id: &str,
) -> Result<Vec<er_entities::tag::Tag>, PgError> {
    er_entities::tag::read::for_subject(client, org_id, subject_type, subject_id).await
}

/// Retire a tag. `true` if a live tag was retired, `false` if there was none.
///
/// # Errors
/// Propagates the update error.
pub async fn retire_tag(
    client: &impl GenericClient,
    org_id: &str,
    tag_id: &str,
) -> Result<bool, PgError> {
    Ok(er_entities::tag::update::retire(client, org_id, tag_id).await? == 1)
}

/// Apply a tag to a subject. Idempotent: applying twice is the same fact, and
/// the unique index makes the second a no-op rather than a second row.
///
/// `Ok(false)` means the tag does not exist (or is retired), which the caller
/// maps to 404 — checked here so an apply cannot create a tagging pointing at a
/// tag nobody can see.
///
/// # Errors
/// Propagates the query error.
pub async fn apply_tag(
    client: &impl GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    tag_id: &str,
    subject_type: &str,
    subject_id: &str,
    actor: &str,
) -> Result<bool, PgError> {
    if er_entities::tag::read::by_id(client, org_id, tag_id)
        .await?
        .is_empty()
    {
        return Ok(false);
    }
    let tagging_id = er_ids::new_v7();
    er_entities::tagging::create::apply(
        client,
        &tagging_id,
        org_id,
        dataset_id,
        tag_id,
        subject_type,
        subject_id,
        actor,
    )
    .await?;
    Ok(true)
}

/// Remove one application. `true` if a tagging was removed.
///
/// # Errors
/// Propagates the delete error.
pub async fn unapply_tag(
    client: &impl GenericClient,
    dataset_id: &str,
    tag_id: &str,
    subject_type: &str,
    subject_id: &str,
) -> Result<bool, PgError> {
    Ok(
        er_entities::tagging::delete::unapply(client, dataset_id, tag_id, subject_type, subject_id)
            .await?
            > 0,
    )
}

/// What carries a tag — the filter, and the scope a bulk action by tag reads.
///
/// # Errors
/// Propagates the query error.
pub async fn subjects_for_tag(
    client: &Client,
    dataset_id: &str,
    tag_id: &str,
    subject_type: Option<&str>,
    limit: i64,
) -> Result<Vec<er_entities::tagging::Tagging>, PgError> {
    er_entities::tagging::read::subjects_by_tag(client, dataset_id, tag_id, subject_type, limit)
        .await
}

/// Every tagging of one subject kind in one dataset — the export's prequery,
/// joined client-side against the page of golden records it already holds.
/// Pass one MORE than the cap you can honour: `rows.len() > cap` then means
/// truncated, which the caller must report rather than export past silently.
///
/// # Errors
/// Propagates the query error.
pub async fn taggings_for_dataset(
    client: &Client,
    dataset_id: &str,
    subject_type: &str,
    limit: i64,
) -> Result<Vec<er_entities::tagging::Tagging>, PgError> {
    er_entities::tagging::read::for_dataset(client, dataset_id, subject_type, limit).await
}

/// One live tag by NAME, for resolving a config's approval gate.
///
/// By name because a config is a document a human edits and copies between
/// environments (O9), so an id would not survive the copy. `None` covers both
/// "no such tag" and "it was retired", which are the same answer to a caller:
/// the workflow is not active. Retiring the tag therefore disables the gate,
/// which is what an operator would expect retiring it to do.
///
/// # Errors
/// Propagates the query error.
pub async fn tag_by_name(
    client: &Client,
    org_id: &str,
    name: &str,
) -> Result<Option<er_entities::tag::Tag>, PgError> {
    Ok(er_entities::tag::read::list_active(client, org_id)
        .await?
        .into_iter()
        .find(|tag| tag.name == name))
}

#[cfg(test)]
mod retention_tests {
    use super::retention_days_from;

    /// The D-RETENTION floor is mechanical: below-floor and absent both read
    /// as 400, and only an explicit >= 400 value is taken at its word.
    #[test]
    fn the_retention_floor_clamps_and_defaults() {
        assert_eq!(retention_days_from(None), 400);
        assert_eq!(
            retention_days_from(Some(30)),
            400,
            "below the floor clamps up"
        );
        assert_eq!(retention_days_from(Some(400)), 400);
        assert_eq!(
            retention_days_from(Some(731)),
            731,
            "longer retention is allowed"
        );
        assert_eq!(retention_days_from(Some(-1)), 400);
    }
}

#[cfg(test)]
mod credential_filter_tests {
    use super::credential_key_shape;

    #[test]
    fn the_credential_shapes_are_caught_case_insensitively() {
        for key in [
            "ER_LAKE_S3_SECRET",
            "er_lake_s3_secret",
            "ER_LAKE_S3_KEY_ID",
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "GITHUB_TOKEN",
            "PGPASSWORD",
            "SOME_PRIVATE_KEY",
        ] {
            assert!(credential_key_shape(key).is_some(), "{key} must be refused");
        }
    }

    #[test]
    fn the_live_lake_and_runtime_keys_are_not_credential_shaped() {
        // The filter must never eat the keys an org env legitimately carries.
        for key in [
            "ER_LAKE_CATALOG",
            "ER_LAKE_DATA_PATH",
            "ER_LAKE_METADATA_SCHEMA",
            "ER_LAKE_CATALOG_SCHEMA",
            "ER_LAKE_S3_ENDPOINT",
            "ER_LAKE_S3_REGION",
            "ER_LAKE_S3_URL_STYLE",
            "ER_LAKE_S3_USE_SSL",
            "ER_CONFIG_PATH",
            "ER_LEXICON_PATH",
            "ER_IGNORE_WORDS_PATH",
            "ER_DUCKDB_THREADS",
            "ER_DUCKDB_MEMORY_LIMIT",
            "ER_MODEL_PATH",
        ] {
            assert!(
                credential_key_shape(key).is_none(),
                "{key} must keep working"
            );
        }
    }
}

// ---- delivery provenance (#1296) --------------------------------------------

/// A delivery's provider identity, as the extract knew it.
pub struct DeliveryProvenance<'a> {
    pub org_id: &'a str,
    pub dataset_id: &'a str,
    pub run_id: &'a str,
    pub delivery_id: &'a str,
    pub source: &'a str,
    pub connection_id: &'a str,
    pub object: &'a str,
    /// The source binding whose schedule queued the extract (#1605), when
    /// one did and it checks out against this delivery.
    pub dataset_binding_id: Option<&'a str>,
    pub delivery_sha256: &'a str,
    pub source_sha256: &'a str,
}

/// Why provenance was not recorded.
#[derive(Debug, thiserror::Error)]
pub enum ProvenanceError {
    #[error("recording delivery provenance failed")]
    Db(#[from] PgError),
    /// The run already carries a DIFFERENT provider identity. Never
    /// overwritten: the first writer's row may already have authorized work.
    #[error("run {0} already has a different provenance")]
    Conflict(String),
}

/// Record a delivery's provider provenance, idempotently. A retry with the
/// same identity is a no-op; a different identity for the same run or
/// delivery is refused.
///
/// # Errors
/// [`ProvenanceError::Conflict`] on a conflicting row; the database error otherwise.
pub async fn record_provenance(
    client: &impl tokio_postgres::GenericClient,
    p: &DeliveryProvenance<'_>,
) -> Result<(), ProvenanceError> {
    er_entities::source_delivery_provenance::create::record(
        client,
        &er_ids::new_v7(),
        p.org_id,
        p.dataset_id,
        p.run_id,
        p.delivery_id,
        p.source,
        p.connection_id,
        p.object,
        p.dataset_binding_id,
        p.delivery_sha256,
        p.source_sha256,
    )
    .await?;
    let rows = er_entities::source_delivery_provenance::read::by_runs(
        client,
        p.org_id,
        p.dataset_id,
        p.run_id,
    )
    .await?;
    let same = rows.iter().any(|r| {
        r.delivery_id == p.delivery_id
            && r.source == p.source
            && r.salesforce_connection_id == p.connection_id
            && r.object == p.object
            && r.delivery_sha256 == p.delivery_sha256
            && r.source_sha256 == p.source_sha256
    });
    if same {
        Ok(())
    } else {
        // The insert was a no-op against a row that says something else — the
        // run's row differs, or the delivery is already bound to another run.
        Err(ProvenanceError::Conflict(p.run_id.to_string()))
    }
}

/// The provenance of these runs in one dataset, by run id. A run absent from
/// the map is not provider-provenanced.
///
/// # Errors
/// Propagates the query error.
pub async fn provenance_for_runs(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
    run_ids: &[&str],
) -> Result<
    std::collections::BTreeMap<
        String,
        er_entities::source_delivery_provenance::SourceDeliveryProvenance,
    >,
    PgError,
> {
    let joined = run_ids.join("\u{1f}");
    Ok(
        er_entities::source_delivery_provenance::read::by_runs(client, org_id, dataset_id, &joined)
            .await?
            .into_iter()
            .map(|r| (r.run_id.clone(), r))
            .collect(),
    )
}

/// Sources of a dataset that more than one connection has delivered as: their
/// label cannot confer a provider identity on any record.
///
/// # Errors
/// Propagates the query error.
pub async fn ambiguous_provenance_sources(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
) -> Result<std::collections::BTreeSet<String>, PgError> {
    Ok(
        er_entities::source_delivery_provenance::read::connection_counts(
            client, org_id, dataset_id,
        )
        .await?
        .into_iter()
        .filter(|r| r.connections.unwrap_or(0) > 1)
        .filter_map(|r| r.source)
        .collect(),
    )
}

// ---- merge previews and writeback policy (#1305) ----------------------------

/// Append a writeback policy revision.
///
/// # Errors
/// Propagates the insert error.
#[allow(clippy::too_many_arguments)]
pub async fn append_writeback_policy(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
    connection_id: &str,
    object: &str,
    election_policy: &str,
    allowlist: &serde_json::Value,
    field_mapping: &serde_json::Value,
    actor: &str,
) -> Result<er_entities::writeback_policy::WritebackPolicy, PgError> {
    Ok(er_entities::writeback_policy::create::append(
        client,
        &er_ids::new_v7(),
        org_id,
        dataset_id,
        connection_id,
        object,
        election_policy,
        allowlist,
        field_mapping,
        actor,
    )
    .await?
    .into_iter()
    .next()
    .expect("append RETURNING yields one row"))
}

/// The active policy revision per (connection, object) of a dataset.
///
/// # Errors
/// Propagates the query error.
pub async fn active_writeback_policies(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
) -> Result<Vec<er_entities::writeback_policy::WritebackPolicy>, PgError> {
    er_entities::writeback_policy::read::active(client, org_id, dataset_id).await
}

/// A validated proposal and the context the store needs beside it.
pub struct PreviewToPublish<'a> {
    pub org_id: &'a str,
    pub dataset_id: &'a str,
    pub origin_run_id: &'a str,
    pub policy_id: &'a str,
    pub proposal: &'a crate::writeback::MergeProposal,
    pub persisted: &'a serde_json::Value,
    pub actor: &'a str,
    /// The group's match evidence (#997); `None` when absent.
    pub score: Option<f64>,
}

/// Publish a proposal and supersede the group's older PLANNED previews, with
/// their journal rows. `None` when an identical proposal is already stored —
/// regeneration is idempotent. Runs on the caller's client so the caller owns
/// the transaction (the merge-preview job publishes a batch and moves its
/// checkpoint in one).
///
/// # Errors
/// Propagates the statement error.
pub async fn publish_preview(
    tx: &impl tokio_postgres::GenericClient,
    p: &PreviewToPublish<'_>,
) -> Result<Option<er_entities::merge_preview::MergePreview>, PgError> {
    let content = p.proposal.content();
    let scope = &content.scope;
    let object = match scope.provider.object {
        crate::writeback::MergeObject::Lead => "Lead",
        crate::writeback::MergeObject::Contact => "Contact",
        crate::writeback::MergeObject::Account => "Account",
    };
    let field_changes = serde_json::to_value(&content.field_changes).unwrap_or_default();
    let published = er_entities::merge_preview::create::publish(
        tx,
        &er_ids::new_v7(),
        p.org_id,
        p.dataset_id,
        &scope.provider.connection_id,
        object,
        &scope.entity_id,
        p.proposal.fingerprint(),
        i64::from(crate::writeback::PersistedProposalV1::FORMAT_VERSION),
        scope.lake_snapshot,
        p.origin_run_id,
        p.policy_id,
        &content.master.record_key,
        i64::try_from(content.victims.len() + 1).unwrap_or(i64::MAX),
        p.score,
        p.persisted,
        &field_changes,
        None,
        "unavailable",
    )
    .await?
    .into_iter()
    .next();
    if let Some(row) = &published {
        let superseded = er_entities::merge_preview::update::supersede(
            tx,
            p.org_id,
            p.dataset_id,
            &scope.provider.connection_id,
            object,
            &scope.entity_id,
            &row.fingerprint,
        )
        .await?;
        for old in &superseded {
            er_entities::merge_preview_journal::create::append(
                tx,
                &er_ids::new_v7(),
                p.org_id,
                p.dataset_id,
                &old.id,
                Some("planned"),
                "superseded",
                &old.fingerprint,
                p.actor,
            )
            .await?;
        }
        er_entities::merge_preview_journal::create::append(
            tx,
            &er_ids::new_v7(),
            p.org_id,
            p.dataset_id,
            &row.id,
            None,
            "planned",
            &row.fingerprint,
            p.actor,
        )
        .await?;
    }
    Ok(published)
}

/// What a decision on a preview came to.
pub enum Decision {
    /// This request moved it.
    Decided(er_entities::merge_preview::MergePreview),
    /// It was already in the requested state for this fingerprint.
    AlreadyDecided(er_entities::merge_preview::MergePreview),
    /// It names a different fingerprint than the request.
    StaleFingerprint,
    /// It is in another state; the decision cannot apply.
    NotPlanned(String),
    NotFound,
}

/// Approve or reject a preview: the compare-and-set and its journal row in one
/// transaction.
///
/// # Errors
/// Propagates the transaction error.
#[allow(clippy::too_many_arguments)]
pub async fn decide_preview(
    client: &mut Client,
    org_id: &str,
    dataset_id: &str,
    id: &str,
    fingerprint: &str,
    to_status: &str,
    actor: &str,
    reason: Option<&str>,
) -> Result<Decision, PgError> {
    let tx = client.transaction().await?;
    let moved = er_entities::merge_preview::update::decide(
        &tx,
        to_status,
        actor,
        reason,
        id,
        org_id,
        dataset_id,
        fingerprint,
    )
    .await?
    .into_iter()
    .next();
    if let Some(row) = moved {
        er_entities::merge_preview_journal::create::append(
            &tx,
            &er_ids::new_v7(),
            org_id,
            dataset_id,
            &row.id,
            Some("planned"),
            to_status,
            &row.fingerprint,
            actor,
        )
        .await?;
        tx.commit().await?;
        return Ok(Decision::Decided(row));
    }
    tx.rollback().await?;
    let Some(row) = er_entities::merge_preview::read::by_id(client, id, org_id, dataset_id)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Decision::NotFound);
    };
    Ok(if row.fingerprint != fingerprint {
        Decision::StaleFingerprint
    } else if row.status == to_status {
        Decision::AlreadyDecided(row)
    } else {
        Decision::NotPlanned(row.status)
    })
}

/// Move a dataset's merge-preview checkpoint from what the job read to
/// `next`. `false` when it moved underneath the job: the caller fails rather
/// than skipping runs.
///
/// # Errors
/// Propagates the statement error.
#[allow(clippy::too_many_arguments)]
pub async fn advance_preview_watermark(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
    expected: Option<&crate::preview_job::Checkpoint>,
    next: &crate::preview_job::Checkpoint,
    lake_snapshot: i64,
    job_id: &str,
) -> Result<bool, PgError> {
    let rows = match expected {
        None => {
            er_entities::merge_preview_watermark::create::advance(
                client,
                &er_ids::new_v7(),
                org_id,
                dataset_id,
                next.snapshot_end,
                &next.run_id,
                lake_snapshot,
                job_id,
                "",
            )
            .await?
        }
        Some(e) => {
            er_entities::merge_preview_watermark::update::advance(
                client,
                next.snapshot_end,
                &next.run_id,
                lake_snapshot,
                job_id,
                org_id,
                dataset_id,
                e.snapshot_end,
                &e.run_id,
            )
            .await?
        }
    };
    Ok(!rows.is_empty())
}

/// A dataset's merge-preview checkpoint.
///
/// # Errors
/// Propagates the query error.
pub async fn preview_watermark(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
) -> Result<Option<crate::preview_job::Checkpoint>, PgError> {
    Ok(
        er_entities::merge_preview_watermark::read::get(client, org_id, dataset_id)
            .await?
            .into_iter()
            .next()
            .map(|w| crate::preview_job::Checkpoint {
                snapshot_end: w.run_snapshot_end,
                run_id: w.run_id,
            }),
    )
}

/// The work-order context of a merge_preview job: policies, provenance,
/// ambiguous sources and the checkpoint, as the pod reads them.
///
/// # Errors
/// Propagates a query error.
pub async fn preview_context(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
) -> Result<crate::preview_job::PreviewContext, PgError> {
    let policies = active_writeback_policies(client, org_id, dataset_id)
        .await?
        .into_iter()
        .map(|p| crate::preview_job::PolicyCtx {
            id: p.id,
            connection_id: p.salesforce_connection_id,
            object: p.object,
            election_policy: p.election_policy,
            writeback_allowlist: serde_json::from_value(p.writeback_allowlist).unwrap_or_default(),
            field_mapping: serde_json::from_value(p.field_mapping).unwrap_or_default(),
        })
        .collect();
    let provenance =
        er_entities::source_delivery_provenance::read::for_dataset(client, org_id, dataset_id)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.run_id,
                    crate::preview_job::ProvenanceCtx {
                        source: r.source,
                        connection_id: r.salesforce_connection_id,
                        object: r.object,
                    },
                )
            })
            .collect();
    Ok(crate::preview_job::PreviewContext {
        watermark: preview_watermark(client, org_id, dataset_id).await?,
        policies,
        provenance,
        ambiguous: ambiguous_provenance_sources(client, org_id, dataset_id).await?,
        upsert_policies: er_entities::upsert_policy::read::active(client, org_id, dataset_id)
            .await?
            .into_iter()
            .map(|p| crate::preview_job::UpsertPolicyCtx {
                id: p.id,
                connection_id: p.salesforce_connection_id,
                object: p.object,
                external_id_field: p.external_id_field,
                field_mapping: serde_json::from_value(p.field_mapping).unwrap_or_default(),
                writeback_allowlist: serde_json::from_value(p.writeback_allowlist)
                    .unwrap_or_default(),
                sources: serde_json::from_value(p.sources).unwrap_or_default(),
            })
            .collect(),
    })
}
