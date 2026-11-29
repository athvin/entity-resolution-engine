//! Account golden generation shared by embedded execution and the remote pilot.
//! Intermediates live in the native temporary catalog. Publication replaces both
//! lake relations in one transaction, so a reader never sees half an assembly.

use anyhow::{Result, anyhow, ensure};
use er_config::Config;
use er_entities::execution::{Executor, Parameter};

/// Execute the existing account survivorship generators on one pinned session.
///
/// # Errors
/// Refuses person configuration and propagates execution failures. A failed or
/// uncertain commit is never replayed. The caller must close the session.
pub fn run_account<E: Executor>(session: &E, config: &Config, run_at: &str) -> Result<()> {
    run_account_guarded(session, config, run_at, None, || Ok(()))
}

/// The lake commit tag written inside the publication transaction. DuckLake
/// stores it in the snapshot row COMMIT creates, so it exists exactly when the
/// transaction committed — the evidence remote recovery reads after an
/// interrupted COMMIT. Requires the lake to be attached as `lake`.
const RECEIPT_SQL: &str = "CALL lake.set_commit_message('er', 'golden', extra_info => ?)";

/// As `run_account`, checking the attempt fence before opening and committing.
/// `receipt`, when given, is tagged onto the publishing commit.
///
/// # Errors
/// The guard refuses lost ownership or cancellation; execution errors propagate.
pub fn run_account_guarded<E: Executor>(
    session: &E,
    config: &Config,
    run_at: &str,
    receipt: Option<&str>,
    guard: impl Fn() -> Result<()>,
) -> Result<()> {
    guard()?;
    ensure!(
        !config.entity_type.is_person(),
        "remote golden pilot requires an account dataset"
    );
    let execute = |sql: &str| {
        session
            .query(sql, &[])
            .map(|_| ())
            .map_err(|e| anyhow!("{e}"))
    };
    let lineage = er_golden::acct_golden_lineage_sql(
        config,
        crate::ACCT_INT_STD_RECORDS,
        crate::ENTITY_MEMBERSHIP,
        crate::ENTITIES,
        run_at,
    )?;
    let records = er_golden::acct_golden_records_sql(
        config,
        "temp.main.er_golden_lineage",
        crate::ACCT_INT_STD_RECORDS,
        crate::ENTITY_MEMBERSHIP,
        crate::ENTITIES,
        run_at,
    );
    let overrides = OverrideTables {
        entity: lake_has_table(session, "golden_overrides")?,
        record: lake_has_table(session, "golden_record_overrides")?,
    };
    execute("BEGIN TRANSACTION")?;
    let result = (|| {
        execute(&format!(
            "CREATE OR REPLACE TEMP TABLE er_golden_lineage AS {lineage}"
        ))?;
        execute(&format!(
            "CREATE OR REPLACE TEMP TABLE er_golden_records AS {records}"
        ))?;
        apply_overrides(session, &overrides, run_at)?;
        for (target, source) in [
            (crate::ACCT_GOLDEN_LINEAGE, "temp.main.er_golden_lineage"),
            (crate::ACCT_GOLDEN_RECORDS, "temp.main.er_golden_records"),
        ] {
            execute(&format!("DROP TABLE IF EXISTS {target}"))?;
            execute(&format!("CREATE TABLE {target} AS SELECT * FROM {source}"))?;
        }
        if let Some(receipt) = receipt {
            session
                .query(RECEIPT_SQL, &[Parameter::Text(receipt.to_owned())])
                .map(|_| ())
                .map_err(|e| anyhow!("{e}"))?;
        }
        guard()?;
        execute("COMMIT")
    })();
    if result.is_err() {
        // Remote transports refuse this if execution is uncertain; they must
        // never recreate the session or replay the publication to roll it back.
        let _ = execute("ROLLBACK");
    }
    result
}

/// Whether the lake holds `table`. The override tables are created lazily by
/// the first steward override, so a lake that never had one has neither.
fn lake_has_table<E: Executor>(session: &E, table: &str) -> Result<bool> {
    let batches = session
        .query(
            "SELECT 1 FROM duckdb_tables() \
             WHERE database_name = 'lake' AND schema_name = 'main' AND table_name = ?",
            &[Parameter::Text(table.to_owned())],
        )
        .map_err(|e| anyhow!("{e}"))?;
    Ok(batches.iter().any(|b| b.num_rows() > 0))
}

/// Which override tables the lake holds, probed BEFORE the publication
/// transaction opens: a failed statement inside it would abort the whole
/// transaction.
struct OverrideTables {
    entity: bool,
    record: bool,
}

/// Apply the steward golden overrides over the assembled account rows, before
/// they are published (#1370): first the entity-keyed mass updates, then the
/// merge dialog's record-keyed choices, so a dialog choice wins, as on the
/// person path. A NULL value is a cleared field. With neither table present
/// nothing runs and the assembly is byte-identical.
fn apply_overrides<E: Executor>(session: &E, tables: &OverrideTables, run_at: &str) -> Result<()> {
    let update = |sql: String| {
        session
            .query(&sql, &[Parameter::Text(run_at.to_owned())])
            .map(|_| ())
            .map_err(|e| anyhow!("{e}"))
    };
    if tables.entity {
        for attr in crate::ACCT_OVERRIDABLE_GOLDEN_ATTRS {
            update(format!(
                "UPDATE temp.main.er_golden_records SET {attr} = (\
                   SELECT o.value FROM lake.main.golden_overrides o \
                   WHERE o.entity_id = er_golden_records.id AND o.attribute = '{attr}'), \
                 updated_at = ?::timestamp \
                 WHERE er_golden_records.id IN (\
                   SELECT entity_id FROM lake.main.golden_overrides WHERE attribute = '{attr}')"
            ))?;
        }
    }
    if tables.record {
        let membership = crate::ENTITY_MEMBERSHIP;
        for attr in crate::ACCT_OVERRIDABLE_GOLDEN_ATTRS {
            update(format!(
                "UPDATE temp.main.er_golden_records SET {attr} = (\
                   SELECT o.value FROM lake.main.golden_record_overrides o \
                   JOIN {membership} m \
                     ON m.record_key = o.record_key AND m.entity_id = er_golden_records.id \
                   WHERE o.attribute = '{attr}' \
                   ORDER BY o.created_at DESC, o.record_key LIMIT 1), \
                 updated_at = ?::timestamp \
                 WHERE er_golden_records.id IN (\
                   SELECT m.entity_id FROM lake.main.golden_record_overrides o \
                   JOIN {membership} m ON m.record_key = o.record_key \
                   WHERE o.attribute = '{attr}')"
            ))?;
        }
    }
    Ok(())
}
