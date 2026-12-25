//! Named, idempotent fixups: the operations the declarative reconciler
//! deliberately never performs.
//!
//! The entity framework has no migration files. The baseline replay only ever
//! runs `CREATE … IF NOT EXISTS`, and the reconciler's column pass only ever
//! ADDs — its separate online index pass converges declared indexes, but the
//! column pass never rewrites a natural key's in-table UNIQUE, backfills data,
//! or tightens a NOT NULL ([`er_entity_diff`]'s `Severity::Ahead` is tolerance,
//! not amnesia). Everything in that gap is a
//! **fixup**: a named Rust step, idempotent by construction, recorded by name
//! in `public.fixups` so it runs semantics-once. Safe entries are applied by
//! [`crate::pg::ensure_schema`] under the schema advisory lock. Contract entries
//! run only in [`crate::pg::migrate_contract`] after the deploy's post-retire
//! serving and worker identity gates.
//!
//! Two phases, because the reconciler sits between them and both orders are
//! load-bearing:
//!
//! - [`Phase::BeforeReconcile`] — constraint surgery the reconciler would
//!   otherwise refuse: a `SET NOT NULL` must land before the reconciler
//!   compares live nullability against a tightened declaration, or the boot
//!   stops on a "breaking" difference the very next statement would have
//!   resolved.
//! - [`Phase::AfterReconcile`] — data work that needs the reconciler's ADD
//!   COLUMNs to exist: backfills and derived rows. On a fresh database the
//!   baseline already created everything, so the phase split costs nothing
//!   there.
//!
//! Names are append-only, `NNNN_` ordered, and never reused — the ledger row
//! is what "already ran" means, so renaming a shipped fixup would re-run it.
//!
//! Not everything transition-shaped is a fixup. [`ensure_default_datasets`]
//! runs on **every** boot, because "each org has a `default` dataset" is a
//! convergence invariant, not an event: an org created after a one-shot sweep
//! ran would be missed forever, and one `ON CONFLICT DO NOTHING` per org per
//! boot is what idempotence is for.

use tokio_postgres::Client;

use crate::pg::SchemaError;

/// Where a fixup runs relative to the reconciler pass.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    BeforeReconcile,
    AfterReconcile,
}

/// Whether a fixup removes something an older release still reads.
///
/// Every fixup must say. That is the whole mechanism: the registry below cannot
/// be appended to without classifying the new entry, and `Contract` cannot be
/// written without naming the catalog it became safe after. A reviewer sees the
/// claim; `contract_allowed` enforces it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Additive, or data-only. Safe whatever else is running.
    Safe,
    /// Removes or tightens something. `after` is the catalog hash of the
    /// release that STOPPED READING it — the expand half. This fixup is the
    /// contract half, and it may not run until the store has recorded that
    /// release, which is what makes "you cannot contract in the same release
    /// that expanded" mechanical rather than a convention.
    ///
    /// The guard shipped one release before its first user, which is the only
    /// order that makes a first user safe: a guard added alongside the first
    /// removal could not have gated it. `0013_drop_org_scoped_unique_keys` and
    /// `0015_dataset_id_org_unique_contract` are its current gated entries.
    Contract { after: &'static str },
    /// Destructive, but shipped before this guard existed, so no `after` hash
    /// was ever recorded and there is nothing to check against. **Never use for
    /// a new fixup** — the variant exists so the two that predate the guard are
    /// labelled honestly rather than mis-declared `Safe`.
    ContractUngated { why: &'static str },
}

/// The ordered fixup list. Append only; a retired fixup keeps its ledger row,
/// so its name is never reused.
const FIXUPS: &[(&str, Phase, Kind)] = &[
    (
        "0002_backfill_dataset_ids",
        Phase::AfterReconcile,
        Kind::Safe,
    ),
    (
        "0003_per_dataset_locks",
        Phase::AfterReconcile,
        Kind::ContractUngated {
            why: "drops the superseded org-level locks and the retired \
                  tenant_schema_states UNIQUE. Shipped with the dataset \
                  switchover and already applied on every live store, so there \
                  is no release boundary left to gate on.",
        },
    ),
    (
        "0004_dataset_id_required",
        Phase::BeforeReconcile,
        // Expand: add, backfill and tighten dataset_id. The org-keyed uniques
        // whose arbiter semantics old code needs move to 0015's post-retire
        // contract rather than making the expand half impossible.
        Kind::Safe,
    ),
    (
        "0005_tag_kind",
        Phase::BeforeReconcile,
        // `tags.kind` is NOT NULL, and the differ classifies a missing column
        // on nullability alone — so without this fixup every store that
        // already has `tags` would refuse to boot (ERR_SCHEMA_BREAKING) on
        // the release that introduced the column. Safe: it adds a column with
        // a default, which older releases never read — their INSERTs name
        // their columns, so the default fills, and their SELECTs enumerate
        // the columns they know.
        Kind::Safe,
    ),
    (
        "0006_per_dataset_correction_schedule",
        Phase::AfterReconcile,
        // Drops `schedules_one_correction_per_org`, which the per-dataset
        // unique replaces. Safe: it only loosens — no release ever relied on
        // the org-wide uniqueness, because `ensure_config_owned` already
        // checks by dataset — and while it stood, publishing a config to a
        // second dataset failed with a unique violation (#1010).
        Kind::Safe,
    ),
    (
        "0007_per_dataset_model_keys",
        Phase::AfterReconcile,
        // Drops `matching_models_org_name_version` and
        // `matching_models_one_active_per_name`. The per-dataset uniques
        // replace them (#1444). Safe for the same reason as 0006: it only
        // loosens. Every model statement already allocates, activates and
        // reads by dataset, so no release relied on org-wide uniqueness. While
        // the org-scoped keys stood, a second dataset's first model under the
        // default name failed with a unique violation.
        Kind::Safe,
    ),
    (
        "0008_ai_usage_purposes",
        Phase::AfterReconcile,
        // Re-syncs `ai_usage_records.purpose`'s CHECK to the catalog's
        // accepted values, which gained `source_analysis` (#1614). The
        // reconciler compares neither CHECKs nor `accepted_values`, and the
        // baseline only ADDs a CHECK when the column has none — so a store
        // born on #1613's release keeps refusing the new purpose without this.
        // Safe: it only widens the accepted set, and no release reads the
        // constraint.
        Kind::Safe,
    ),
    (
        "0009_ai_usage_purposes_survivorship",
        Phase::AfterReconcile,
        // The same re-sync for `survivorship_suggest` (#1617). A new ledger
        // name rather than re-running 0008: a store that already applied 0008
        // never runs it again. Safe for 0008's reason.
        Kind::Safe,
    ),
    (
        "0010_publish_active_starter_configs",
        Phase::AfterReconcile,
        // Marks published the starter configs that auto-provisioning made
        // ACTIVE but never published (#1671): it passed the org id where the
        // dataset id belonged, so the publish matched no row. Safe: data-only,
        // and it only makes a version's state agree with the dataset that
        // already points at it. Every release reads the pointer, not the
        // state, to choose a config, so no running code changes course.
        Kind::Safe,
    ),
    (
        "0011_ai_usage_purposes_config",
        Phase::AfterReconcile,
        // The same re-sync as 0008 for the config studio's assistants,
        // `config_explain` and `config_author` (#1717). Safe for 0008's reason.
        Kind::Safe,
    ),
    (
        "0012_ai_usage_purposes_narrative",
        Phase::AfterReconcile,
        // The same re-sync for the profile narrative and enrichment,
        // `profile_narrative` and `enrich` (#1718). Safe for 0008's reason.
        Kind::Safe,
    ),
    (
        "0013_drop_org_scoped_unique_keys",
        Phase::AfterReconcile,
        // The contract half of #1670. Drops `pair_labels_org_pair`,
        // `s3_ingest_cursors_org_source` and `entity_links_org_pair_kind`: the
        // org-scoped uniques that let a second dataset's row take the first's.
        // A CONTRACT, not Safe like 0006/0007, because releases before the
        // expand half named these indexes as their `ON CONFLICT` arbiter, so a
        // pod of such a release fails every upsert once they are gone. The
        // expand half (#1699, merged as 76306d09) re-pointed every upsert at
        // the per-dataset uniques, and `after` is ITS catalog. Until a store
        // has recorded that catalog, an older pod may still be serving.
        //
        // Also drops `s3_ingest_cursors_dataset`, a non-unique index on the
        // exact columns of the new `s3_ingest_cursors_dataset_source` unique.
        // Nothing names an index in a query, so no release relies on it, and
        // its removal from the catalog is also what gives this release a
        // catalog of its own to contract from.
        Kind::Contract {
            after: "e25bfd292b19ea03d2c44d74853fc2861bd7aa4b50b9c29ca9688c07603046c0",
        },
    ),
    (
        "0014_ai_usage_purposes_assistant",
        Phase::AfterReconcile,
        // Widen the existing check for metered browser assistant turns.
        Kind::Safe,
    ),
    (
        "0015_dataset_id_org_unique_contract",
        Phase::AfterReconcile,
        Kind::Contract {
            after: "bbb067f8f6e59817fc972f51e6aa03379b9632bc268f189a7b0377fb06d00f87",
        },
    ),
];

/// Unapplied named work for the complete deployment mutation manifest.
pub(crate) async fn manifest_entries(
    client: &Client,
    phase: Phase,
    contracts: bool,
    ledger_exists: bool,
) -> Result<Vec<er_entity_diff::Mutation>, SchemaError> {
    let mut out = Vec::new();
    for (name, declared_phase, kind) in FIXUPS {
        let is_contract = !matches!(kind, Kind::Safe);
        if *declared_phase != phase || is_contract != contracts {
            continue;
        }
        if ledger_exists
            && !er_entities::fixup::read::by_name(client, name)
                .await?
                .is_empty()
        {
            continue;
        }
        let mutation_phase = if is_contract {
            er_entity_diff::MutationPhase::Contract
        } else {
            match phase {
                Phase::BeforeReconcile => er_entity_diff::MutationPhase::BeforeReconcile,
                Phase::AfterReconcile => er_entity_diff::MutationPhase::AfterReconcile,
            }
        };
        out.push(er_entity_diff::Mutation {
            phase: mutation_phase,
            kind: er_entity_diff::MutationKind::Fixup,
            relation: "public.fixups".into(),
            sql: format!("-- fixup: {name}"),
            additive: matches!(kind, Kind::Safe),
        });
    }
    Ok(out)
}

/// May a contract fixup run, given the catalog versions this store has recorded?
///
/// Pure, and separated from the query for that reason: the decision is the part
/// worth testing, and it needs no database to test.
///
/// The rule, and what it does and does not prove:
///
/// - **`after` is in the history** → allow. The store passed through the
///   release that stopped reading the thing, so at some point only code that
///   ignored it was serving.
/// - **The history holds nothing but the current catalog** → allow. The store
///   was born on this release; there is no older version of anything to
///   protect, and refusing here would break every fresh install.
/// - **Otherwise** → refuse. The store has history, but not the history this
///   fixup needs — it jumped from something older straight to here, so a
///   release that still read the thing may never have been retired.
///
/// What it proves is the store's HISTORY, not the absence of old pods. The
/// post-retire command separately requires observed serving and worker image
/// identities before it calls any contract entry.
#[must_use]
pub(crate) fn contract_allowed(after: &str, history: &[String], current: &str) -> bool {
    if history.iter().any(|h| h == after) {
        return true;
    }
    history.iter().all(|h| h == current)
}

/// Run every not-yet-applied SAFE fixup of `phase`, each in its own transaction
/// under the schema-bootstrap advisory lock (two boots racing: the loser waits,
/// re-reads the ledger, and skips).
///
/// # Errors
/// The first fixup that fails stops the boot, exactly as a breaking reconcile
/// does — a half-applied data shape is worse than a loud restart.
pub(crate) async fn apply_fixups(client: &mut Client, phase: Phase) -> Result<(), SchemaError> {
    apply_fixups_matching(client, phase, false).await
}

/// Run only destructive contract entries after the deploy's identity gate.
pub(crate) async fn apply_contract_fixups(client: &mut Client) -> Result<(), SchemaError> {
    apply_fixups_matching(client, Phase::BeforeReconcile, true).await?;
    apply_fixups_matching(client, Phase::AfterReconcile, true).await
}

async fn apply_fixups_matching(
    client: &mut Client,
    phase: Phase,
    contracts: bool,
) -> Result<(), SchemaError> {
    // The ledger is read ONCE, outside the loop: it does not change under us
    // (the advisory lock serialises boots) and a per-fixup query would be the
    // same answer N times.
    let history: Vec<String> = er_entities::schema_migration::read::history(client)
        .await?
        .into_iter()
        .map(|row| row.catalog_hash)
        .collect();
    let current = crate::schema::control_catalog_hash();

    for (name, declared_phase, kind) in FIXUPS {
        let is_contract = !matches!(kind, Kind::Safe);
        if *declared_phase != phase || is_contract != contracts {
            continue;
        }
        let tx = client.transaction().await?;
        tx.execute(
            "SELECT pg_advisory_xact_lock(hashtext('erserver.ensure_schema'), 0)",
            &[],
        )
        .await?;
        if !er_entities::fixup::read::by_name(&tx, name)
            .await?
            .is_empty()
        {
            tx.rollback().await?;
            continue;
        }
        // The contract guard is consulted only for a fixup that has NOT run.
        // Order matters and this is the safe one: once the ledger says applied,
        // the removal has already happened, so refusing here could not undo it
        // — it would only take the store down permanently, on exactly the
        // stores that already migrated successfully.
        if let Kind::Contract { after } = kind {
            // 0004 already dropped these constraints on older stores. Do not
            // demand a historical expand hash when 0015 has no target left;
            // when any target remains, the normal history guard still applies.
            let work_remains = *name != "0015_dataset_id_org_unique_contract"
                || superseded_org_uniques_remain(&tx).await?;
            if work_remains && !contract_allowed(after, &history, &current) {
                // A refusal, not a skip. Skipping would leave the store in the
                // shape the fixup exists to leave behind, silently, and the next
                // boot would skip again — so the removal would never happen and
                // nothing would say so.
                tx.rollback().await?;
                return Err(SchemaError::ContractNotReady {
                    fixup: (*name).to_string(),
                    after: (*after).to_string(),
                });
            }
        }
        run_fixup(&tx, name).await?;
        er_entities::fixup::create::record(&tx, &er_ids::new_v7(), name, &applied_by()).await?;
        tx.commit().await?;
        tracing::info!(er.fixup = %name, "the fixup was applied");
    }
    Ok(())
}

/// One fixup's body, dispatched by its ledger name — a new fixup is one arm
/// here plus one line in [`FIXUPS`].
async fn run_fixup(tx: &tokio_postgres::Transaction<'_>, name: &str) -> Result<(), SchemaError> {
    match name {
        "0002_backfill_dataset_ids" => backfill_dataset_ids(tx).await,
        "0003_per_dataset_locks" => per_dataset_locks(tx).await,
        "0004_dataset_id_required" => dataset_id_required(tx).await,
        "0015_dataset_id_org_unique_contract" => {
            for (relation, columns) in SUPERSEDED_ORG_UNIQUES {
                drop_unique_on(tx, relation, columns).await?;
            }
            Ok(())
        }
        "0005_tag_kind" => tag_kind(tx).await,
        "0006_per_dataset_correction_schedule" => {
            tx.batch_execute("DROP INDEX IF EXISTS public.schedules_one_correction_per_org")
                .await?;
            Ok(())
        }
        "0007_per_dataset_model_keys" => {
            tx.batch_execute(
                "DROP INDEX IF EXISTS public.matching_models_org_name_version;\n\
                 DROP INDEX IF EXISTS public.matching_models_one_active_per_name;",
            )
            .await?;
            Ok(())
        }
        "0008_ai_usage_purposes"
        | "0009_ai_usage_purposes_survivorship"
        | "0011_ai_usage_purposes_config"
        | "0012_ai_usage_purposes_narrative"
        | "0014_ai_usage_purposes_assistant" => {
            resync_accepted_values(tx, "ai_usage_records", "purpose").await
        }
        "0010_publish_active_starter_configs" => publish_active_starter_configs(tx).await,
        "0013_drop_org_scoped_unique_keys" => {
            tx.batch_execute(
                "DROP INDEX IF EXISTS public.pair_labels_org_pair;\n\
                 DROP INDEX IF EXISTS public.s3_ingest_cursors_org_source;\n\
                 DROP INDEX IF EXISTS public.entity_links_org_pair_kind;\n\
                 DROP INDEX IF EXISTS public.s3_ingest_cursors_dataset;",
            )
            .await?;
            Ok(())
        }
        // Reaching this is a FIXUPS entry without a body — a bug in this
        // module, not in any database.
        other => unreachable!("fixup {other} is listed but has no body"),
    }
}

/// Every relation whose rows belong to a dataset, with whether the column is
/// required there. `jobs` and `task_instances` stay nullable: an org-level
/// kind (`provision`, the migrate sweep) has no dataset by design.
const DATASET_SCOPED: &[(&str, bool)] = &[
    ("config_versions", true),
    ("matching_models", true),
    ("schedules", true),
    ("s3_ingest_cursors", true),
    // The Salesforce twin of the row above. No real store predates datasets
    // AND carries this table — it shipped after the re-key — but the aged
    // stores pg_schema_replay/pg_schema_race synthesize drop dataset_id from
    // EVERY table that has one, and a NOT NULL column only heals through this
    // fixup: the reconciler rightly refuses to add it (Breaking).
    ("sf_extract_cursors", true),
    ("pair_labels", true),
    // NULL is meaningful here: provisioning records an ORG-LEVEL lake
    // position before any dataset exists, and the deploy sweep falls back to
    // one for an org the convergence has not met yet.
    ("tenant_schema_states", false),
    ("entity_links", true),
    ("taggings", true),
    ("staged_steward_actions", true),
    // Shipped after the re-key (#1133), like `sf_extract_cursors`: listed so
    // the aged stores the replay tests synthesize heal its NOT NULL column.
    ("remote_attempts", true),
    // Shipped after the re-key (#1296), listed for the same aged-store reason.
    ("source_delivery_provenance", true),
    // Shipped after the re-key (#1305), listed for the same aged-store reason.
    ("writeback_policies", true),
    ("merge_previews", true),
    ("merge_preview_journal", true),
    ("merge_preview_watermarks", true),
    ("merge_applies", true),
    ("merge_apply_operations", true),
    ("merge_restores", true),
    ("merge_restore_steps", true),
    ("merge_auto_approvals", true),
    ("upsert_policies", true),
    ("upsert_previews", true),
    ("upsert_applies", true),
    ("lead_conversions", true),
    ("lead_conversion_applies", true),
    // Shipped after the re-key (#1613), listed for the same aged-store reason.
    ("ai_adjudications", true),
    ("ai_usage_records", true),
    // Shipped after the re-key (#1605), listed for the same aged-store reason.
    ("dataset_bindings", true),
    // Shipped after the re-key (#1607), listed for the same aged-store reason.
    ("result_deliveries", true),
    ("config_job_orders", true),
    ("source_activations", true),
    ("jobs", false),
    ("task_instances", false),
];

/// Stamp every row that predates datasets with its org's `default` dataset.
///
/// Raw SQL rather than declared statements: `dataset_id` is part of the
/// natural key now, and the entity lint rightly refuses an UPDATE that
/// assigns one (E005 — natural identity is written once, at insert). A
/// migration is the exception that proves that rule, and this module is
/// where the repo already keeps migration SQL.
///
/// Touches only NULL rows, so it is idempotent and never rewrites a row that
/// stamped itself.
pub(crate) async fn backfill_dataset_ids(
    tx: &tokio_postgres::Transaction<'_>,
) -> Result<(), SchemaError> {
    for (relation, _) in DATASET_SCOPED {
        tx.batch_execute(&format!(
            "UPDATE public.{relation} c
             SET dataset_id = d.id, updated_at = now()
             FROM public.datasets d
             WHERE d.org_id = c.org_id AND d.name = 'default' AND c.dataset_id IS NULL"
        ))
        .await?;
    }
    Ok(())
}

/// `0003_per_dataset_locks` — retire the per-org writer locks the per-dataset
/// ones supersede. The baseline replay only ever runs `CREATE … IF NOT
/// EXISTS`, so a superseded index persists on live databases forever unless
/// dropped here — and a stale `jobs_one_active_per_org` would silently keep
/// the whole org at one job, which is precisely the limit this program lifts.
/// The `tenant_schema_states` in-table `UNIQUE (org_id)` (generated from its
/// retired natural key) is looked up by column set in `pg_constraint` rather
/// than by name: Postgres named it, and names are the fragile part.
async fn per_dataset_locks(tx: &tokio_postgres::Transaction<'_>) -> Result<(), SchemaError> {
    tx.batch_execute(
        "DROP INDEX IF EXISTS jobs_one_active_per_org;\n\
         DROP INDEX IF EXISTS task_instances_one_pod_per_org;",
    )
    .await?;
    let constraints = tx
        .query(
            "SELECT con.conname FROM pg_constraint con
             JOIN pg_class rel ON rel.oid = con.conrelid
             JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace
             WHERE nsp.nspname = 'public' AND rel.relname = 'tenant_schema_states'
               AND con.contype = 'u'",
            &[],
        )
        .await?;
    for row in constraints {
        let name: String = row.get(0);
        tx.batch_execute(&format!(
            "ALTER TABLE public.tenant_schema_states DROP CONSTRAINT IF EXISTS \"{name}\""
        ))
        .await?;
    }
    Ok(())
}

fn applied_by() -> String {
    format!("er-server {}", env!("CARGO_PKG_VERSION"))
}

/// Give every org its one dataset, named `default`, copying the org's lake
/// env, config pointer, delivery root, auto-ingest fields and active config
/// version **verbatim**: nothing moves on disk or in any catalog, the dataset
/// row simply names what the org row already meant. Runs on every boot
/// (convergence, not an event — see the module docs); the insert is
/// `ON CONFLICT (org_id, name) DO NOTHING`, so an org that already has a
/// `default` dataset is left exactly as it is.
///
/// `entity_type` comes from the org's active published config; an org with no
/// published version defaults to `person` (the config's own default), and the
/// publish-time entity-type guard corrects any mismatch loudly rather than
/// this sweep guessing quietly.
///
/// # Errors
/// Propagates the transaction / query errors (the boot stops, loudly).
pub(crate) async fn ensure_default_datasets(client: &mut Client) -> Result<(), SchemaError> {
    let tx = client.transaction().await?;
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext('erserver.ensure_schema'), 0)",
        &[],
    )
    .await?;
    // Raw and narrow, not the generated `org::read::list`: this runs BEFORE
    // the reconciler, so the generated reader — which names every catalog
    // column — fails on any store that predates the newest `orgs` column.
    // That took down both deploys of #518 (`column "record_allowance" does
    // not exist`); naming only the columns this sweep reads means a new org
    // column can never stop a boot here again.
    let orgs: Vec<OrgSeed> = tx
        .query(
            "SELECT id, config_path, env, drop_root, s3_ingest_bucket, s3_ingest_prefix,
                    active_config_version, state
             FROM public.orgs",
            &[],
        )
        .await?
        .iter()
        .map(|row| OrgSeed {
            id: row.get("id"),
            config_path: row.get("config_path"),
            env: row.get("env"),
            drop_root: row.get("drop_root"),
            s3_ingest_bucket: row.get("s3_ingest_bucket"),
            s3_ingest_prefix: row.get("s3_ingest_prefix"),
            active_config_version: row.get("active_config_version"),
            state: row.get("state"),
        })
        .collect();
    for org in &orgs {
        ensure_default_dataset_for(&tx, org).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The org fields the default-dataset sweep copies — and nothing else, so the
/// pre-reconcile read never names a column the store may not have yet.
pub(crate) struct OrgSeed {
    pub(crate) id: String,
    pub(crate) config_path: String,
    pub(crate) env: serde_json::Value,
    pub(crate) drop_root: Option<String>,
    pub(crate) s3_ingest_bucket: Option<String>,
    pub(crate) s3_ingest_prefix: Option<String>,
    pub(crate) active_config_version: Option<i64>,
    pub(crate) state: String,
}

impl From<er_entities::org::Org> for OrgSeed {
    fn from(o: er_entities::org::Org) -> Self {
        Self {
            id: o.id,
            config_path: o.config_path,
            env: o.env,
            drop_root: o.drop_root,
            s3_ingest_bucket: o.s3_ingest_bucket,
            s3_ingest_prefix: o.s3_ingest_prefix,
            active_config_version: o.active_config_version,
            state: o.state,
        }
    }
}

/// The per-org body of [`ensure_default_datasets`], also run inline where an
/// org is created so its dataset exists from the first moment rather than at
/// the next boot.
pub(crate) async fn ensure_default_dataset_for(
    client: &impl tokio_postgres::GenericClient,
    org: &OrgSeed,
) -> Result<(), SchemaError> {
    let entity_type = match org.active_config_version {
        Some(version) => {
            // Raw, and addressed by ORG — the two reasons are the same one.
            // This runs before `0004_dataset_id_required` has filled
            // `dataset_id`, on a store where the column may be NULL or not
            // yet exist, so a generated reader would decode a now-required
            // field and panic. It is also the only read in the system that
            // legitimately has no dataset to address: it exists to decide
            // what the first dataset should be.
            //
            // `LIMIT 1`, not `query_opt`: config versions are numbered per
            // dataset, so once an org has a second dataset that published
            // its own v1 this matches two rows. `query_opt` then fails with
            // RowCount and the control plane refuses every boot (#1445). An
            // org with a second dataset already has its `default`, and the
            // ensure below is ON CONFLICT DO NOTHING, so which row answers
            // only matters when there is exactly one.
            client
                .query(
                    "SELECT yaml FROM public.config_versions
                     WHERE org_id = $1 AND version = $2
                     LIMIT 1",
                    &[&org.id, &version],
                )
                .await?
                .first()
                .and_then(|row| er_config::load_config_str(row.get::<_, &str>("yaml")).ok())
                .map_or("person", |c| match c.entity_type {
                    er_config::EntityType::Person => "person",
                    er_config::EntityType::Account => "account",
                })
        }
        None => "person",
    };
    ensure_default_dataset_typed(client, org, entity_type).await
}

/// The ensure itself, with the entity type decided by the caller.
async fn ensure_default_dataset_typed(
    client: &impl tokio_postgres::GenericClient,
    org: &OrgSeed,
    entity_type: &str,
) -> Result<(), SchemaError> {
    er_entities::dataset::create::ensure(
        client,
        &er_ids::new_v7(),
        &org.id,
        "default",
        None,
        entity_type,
        &org.config_path,
        &org.env,
        org.drop_root.as_deref(),
        org.s3_ingest_bucket.as_deref(),
        org.s3_ingest_prefix.as_deref(),
        org.active_config_version,
        &org.state,
    )
    .await?;
    Ok(())
}

/// [`ensure_default_dataset_for`] by org name, born AS `entity_type` — the
/// auto-provisioning entry (#1721). Provisioning converges the dataset before
/// it publishes the starter as v1, so the active-config lookup would find
/// nothing and answer `person` for every tenant; the caller knows the type of
/// the starter it is about to publish and says so. ON CONFLICT DO NOTHING like
/// every ensure: an existing default dataset keeps the type it was born with.
pub(crate) async fn ensure_default_dataset_as(
    client: &impl tokio_postgres::GenericClient,
    name: &str,
    entity_type: &str,
) -> Result<(), SchemaError> {
    if let Some(org) = er_entities::org::read::by_name(client, name)
        .await?
        .into_iter()
        .next()
    {
        ensure_default_dataset_typed(client, &OrgSeed::from(org), entity_type).await?;
    }
    Ok(())
}

/// [`ensure_default_dataset_for`] by org name — the create-org handlers'
/// entry, which hold the name rather than the generated row.
pub(crate) async fn ensure_default_dataset_by_name(
    client: &Client,
    name: &str,
) -> Result<(), SchemaError> {
    if let Some(org) = er_entities::org::read::by_name(client, name)
        .await?
        .into_iter()
        .next()
    {
        ensure_default_dataset_for(client, &OrgSeed::from(org)).await?;
    }
    Ok(())
}

/// `0004_dataset_id_required` — make `dataset_id` what the catalog now says
/// it is, on a store that predates it.
///
/// Runs BEFORE the reconciler because the reconciler refuses a live-nullable
/// column against a NOT NULL declaration (`Severity::Breaking`, which stops
/// the boot). It therefore cannot wait for the reconciler to add the column
/// either, so it does that part itself — the one place this module stands in
/// for the differ rather than cleaning up after it.
///
/// Order within the fixup matters: add, fill, then tighten. The default
/// datasets the fill reads are converged by `ensure_schema` immediately
/// before this phase, which is why that call moved ahead of the reconciler.
///
/// The org-keyed uniques the dataset-keyed ones supersede are deliberately not
/// dropped here: old upserts still name them as arbiters during expand. Fixup
/// 0015 drops them by COLUMN SET in the post-retire contract, because Postgres
/// named those in-table constraints and names are the fragile part.
async fn dataset_id_required(tx: &tokio_postgres::Transaction<'_>) -> Result<(), SchemaError> {
    for (relation, required) in DATASET_SCOPED {
        tx.batch_execute(&format!(
            "ALTER TABLE public.{relation}
             ADD COLUMN IF NOT EXISTS dataset_id text REFERENCES datasets(id)"
        ))
        .await?;
        if *required {
            tx.batch_execute(&format!(
                "UPDATE public.{relation} c
                 SET dataset_id = d.id
                 FROM public.datasets d
                 WHERE d.org_id = c.org_id AND d.name = 'default' AND c.dataset_id IS NULL"
            ))
            .await?;
            tx.batch_execute(&format!(
                "ALTER TABLE public.{relation} ALTER COLUMN dataset_id SET NOT NULL"
            ))
            .await?;
        }
    }
    Ok(())
}

/// 0010: the starter configs auto-provisioning activated but never published
/// (#1671) become what they always were in effect: published, tier `C`, as of
/// when they were created, which is when the dataset began pointing at them.
///
/// The match is narrow on purpose. A version that is the dataset's ACTIVE one
/// yet still `draft` with no `published_at` has exactly one origin: every
/// other path that moves the pointer publishes the version in the same call
/// (`pg::publish_config_version`). Any other draft is a real draft and is left
/// alone.
async fn publish_active_starter_configs(
    tx: &tokio_postgres::Transaction<'_>,
) -> Result<(), SchemaError> {
    let fixed = tx
        .execute(
            "UPDATE public.config_versions cv
             SET state = 'published', tier = coalesce(cv.tier, 'C'),
                 published_at = cv.created_at, updated_at = now()
             FROM public.datasets d
             WHERE d.id = cv.dataset_id AND d.active_config_version = cv.version
               AND cv.state = 'draft' AND cv.published_at IS NULL",
            &[],
        )
        .await?;
    tracing::info!(
        er.rows = fixed,
        "active starter configs that were never published are now published"
    );
    Ok(())
}

/// 0005: `tags.kind` arrived NOT NULL, and the differ reads a missing NOT NULL
/// column as breaking regardless of its default — so the column is added here,
/// before the reconcile that would otherwise refuse it. Postgres fills the
/// default for existing rows without a rewrite (11+), and `IF NOT EXISTS`
/// keeps the replay idempotent on stores born after the column shipped.
///
/// The `kind IN ('user','system')` CHECK exists only on stores born fresh —
/// the reconciler's add-column path emits no constraints, and this fixup
/// matches that deliberately: enforcement is the route's (the create path
/// hardcodes the value), so old and new stores differ only in where a bug
/// would be caught, not in what is accepted. `apply_min_role` is nullable and
/// needs no fixup — the reconcile adds it on its own.
async fn tag_kind(tx: &tokio_postgres::Transaction<'_>) -> Result<(), SchemaError> {
    tx.batch_execute(
        "ALTER TABLE public.tags
         ADD COLUMN IF NOT EXISTS kind text NOT NULL DEFAULT 'user'",
    )
    .await?;
    Ok(())
}

/// Replace every single-column CHECK on `relation.column` with the one the
/// compiled catalog declares for it.
///
/// Reads the values from the catalog rather than restating them, so the next
/// widening is one new ledger name calling this again, with nothing to keep in
/// step. Dropped by what Postgres recorded rather than by name, because the
/// baseline's CHECK is unnamed and a store may carry it under either name the
/// two DDL paths (inline at CREATE, or the `ADD CHECK` block) produce.
async fn resync_accepted_values(
    tx: &tokio_postgres::Transaction<'_>,
    relation: &str,
    column: &str,
) -> Result<(), SchemaError> {
    let catalog = er_entities::catalog::catalog();
    let values = catalog
        .entities()
        .iter()
        .find(|e| e.relation == relation)
        .and_then(|e| e.columns.iter().find(|c| c.name == column))
        .and_then(|c| c.accepted_values.clone())
        .unwrap_or_else(|| {
            // A fixup naming a column the catalog does not constrain is a bug
            // in this module, not in any database.
            unreachable!("{relation}.{column} declares no accepted_values")
        });
    let rows = tx
        .query(
            "SELECT c.conname FROM pg_constraint c
             JOIN pg_class rel ON rel.oid = c.conrelid
             JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace
             JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
             WHERE nsp.nspname = 'public' AND rel.relname = $1 AND c.contype = 'c'
               AND cardinality(c.conkey) = 1 AND a.attname = $2",
            &[&relation, &column],
        )
        .await?;
    for row in rows {
        let name: String = row.get(0);
        tx.batch_execute(&format!(
            "ALTER TABLE public.{relation} DROP CONSTRAINT IF EXISTS \"{name}\""
        ))
        .await?;
    }
    let set = values
        .iter()
        .map(|v| format!("'{}'", v.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(", ");
    tx.batch_execute(&format!(
        "ALTER TABLE public.{relation} ADD CHECK ({column} IN ({set}))"
    ))
    .await?;
    Ok(())
}

/// The org-keyed uniques the dataset-keyed natural keys replace, by the
/// column set Postgres recorded for them.
const SUPERSEDED_ORG_UNIQUES: &[(&str, &[&str])] = &[
    ("config_versions", &["org_id", "version"]),
    ("matching_models", &["org_id", "name", "version"]),
    ("pair_labels", &["org_id", "rec_a_key", "rec_b_key"]),
    ("s3_ingest_cursors", &["org_id", "source"]),
    (
        "entity_links",
        &["org_id", "parent_entity_id", "child_entity_id", "kind"],
    ),
];

/// Find the unique constraint on `relation` whose columns are exactly
/// `columns`, whatever Postgres called it.
///
/// Column-set precise, unlike `0003`'s sweep of every unique on one table:
/// here the NEW natural key is also a unique constraint on the same
/// relation, and dropping it would undo the re-key in the same breath.
async fn unique_constraint_names_on(
    tx: &tokio_postgres::Transaction<'_>,
    relation: &str,
    columns: &[&str],
) -> Result<Vec<String>, SchemaError> {
    let rows = tx
        .query(
            "SELECT con.conname,
                    array_agg(att.attname::text ORDER BY att.attname) AS cols
             FROM pg_constraint con
             JOIN pg_class rel ON rel.oid = con.conrelid
             JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace
             JOIN unnest(con.conkey) AS k(attnum) ON true
             JOIN pg_attribute att ON att.attrelid = rel.oid AND att.attnum = k.attnum
             WHERE nsp.nspname = 'public' AND rel.relname = $1 AND con.contype = 'u'
             GROUP BY con.conname",
            &[&relation],
        )
        .await?;
    let mut want: Vec<&str> = columns.to_vec();
    want.sort_unstable();
    Ok(rows
        .into_iter()
        .filter(|row| {
            let cols: Vec<String> = row.get(1);
            cols == want
        })
        .map(|row| row.get(0))
        .collect())
}

async fn superseded_org_uniques_remain(
    tx: &tokio_postgres::Transaction<'_>,
) -> Result<bool, SchemaError> {
    for (relation, columns) in SUPERSEDED_ORG_UNIQUES {
        if !unique_constraint_names_on(tx, relation, columns)
            .await?
            .is_empty()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn drop_unique_on(
    tx: &tokio_postgres::Transaction<'_>,
    relation: &str,
    columns: &[&str],
) -> Result<(), SchemaError> {
    for name in unique_constraint_names_on(tx, relation, columns).await? {
        tx.batch_execute(&format!(
            "ALTER TABLE public.{relation} DROP CONSTRAINT IF EXISTS \"{name}\""
        ))
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Kind, contract_allowed};

    const EXPAND: &str = "aaaa1111";
    const OLDER: &str = "0000cccc";
    const CURRENT: &str = "bbbb2222";

    fn history(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn allowed_when_the_expand_release_is_in_the_history() {
        // The store passed through the release that stopped reading the thing,
        // so at some point only code that ignored it was serving.
        assert!(contract_allowed(
            EXPAND,
            &history(&[OLDER, EXPAND, CURRENT]),
            CURRENT
        ));
    }

    #[test]
    fn refused_when_the_store_skipped_the_expand_release() {
        // Jumped from something older straight to here: a release that still
        // read the thing may never have been retired. This is the case the
        // guard exists for.
        assert!(!contract_allowed(
            EXPAND,
            &history(&[OLDER, CURRENT]),
            CURRENT
        ));
    }

    #[test]
    fn allowed_on_a_store_born_on_this_release() {
        // Nothing older exists to protect, and refusing here would break every
        // fresh install — which is the way a guard like this usually goes
        // wrong.
        assert!(contract_allowed(EXPAND, &history(&[CURRENT]), CURRENT));
        assert!(contract_allowed(
            EXPAND,
            &history(&[CURRENT, CURRENT, CURRENT]),
            CURRENT
        ));
    }

    #[test]
    fn allowed_on_an_empty_ledger() {
        // The very first boot, before the reconciler has written anything.
        assert!(contract_allowed(EXPAND, &[], CURRENT));
    }

    #[test]
    fn refused_when_only_an_older_version_is_recorded() {
        // History exists but predates the expand release entirely.
        assert!(!contract_allowed(EXPAND, &history(&[OLDER]), CURRENT));
    }

    #[test]
    fn no_registered_contract_may_name_the_current_catalog() {
        // "You cannot contract in the same release that expanded" — if `after`
        // were this build's own catalog hash, the guard would pass trivially on
        // the very release that introduced the removal, which is the mistake it
        // exists to prevent. Checked over the real registry, so adding such a
        // fixup fails here rather than in a cluster.
        let current = crate::schema::control_catalog_hash();
        for (name, _, kind) in super::FIXUPS {
            if let Kind::Contract { after } = kind {
                assert_ne!(
                    *after,
                    current.as_str(),
                    "fixup {name} contracts against its own release's catalog"
                );
            }
        }
    }

    #[test]
    fn a_contract_kind_routes_to_the_guard() {
        // The dispatch `apply_fixups` performs, in isolation: only `Contract`
        // consults the history, and the other two run unconditionally. Written
        // as a construction rather than a match over the registry so it keeps
        // asserting the dispatch itself, whatever the registry happens to hold.
        let gated = |kind: Kind| match kind {
            Kind::Contract { after } => Some(after),
            Kind::Safe | Kind::ContractUngated { .. } => None,
        };
        assert_eq!(gated(Kind::Contract { after: EXPAND }), Some(EXPAND));
        assert_eq!(gated(Kind::Safe), None);
        assert_eq!(gated(Kind::ContractUngated { why: "historical" }), None);

        // And the branch it selects does refuse the case it exists for.
        let after = gated(Kind::Contract { after: EXPAND }).unwrap();
        assert!(!contract_allowed(
            after,
            &history(&[OLDER, CURRENT]),
            CURRENT
        ));
    }

    #[test]
    fn the_registry_classifies_every_fixup() {
        // The point of `Kind` is that appending to the registry forces a
        // decision. This asserts the decisions that exist are the ones
        // reviewed: 0005 adds a NOT NULL column with a default — Safe because
        // older releases never read it, and its DDL fills the default for
        // their INSERTs. 0006 drops an org-wide unique the per-dataset one
        // replaces — Safe because it only loosens, and no release relied on it.
        // 0007 does the same for matching_models' two org-scoped uniques
        // (#1444): every model statement was already dataset-scoped. 0008
        // widens `ai_usage_records.purpose`'s CHECK (#1614) — Safe because a
        // wider accepted set refuses nothing an older release writes. 0009 is
        // the same widening for `survivorship_suggest` (#1617). 0010 publishes
        // the active starter configs auto-provisioning never published (#1671)
        // — Safe because it is data-only and every release picks a config by
        // the dataset's pointer, not by the version's state. 0011 is the purpose
        // widening for the config assistants (#1717), and 0012 for the
        // narrative and enrichment (#1718). 0013 drops the
        // org-scoped uniques the per-dataset ones replaced (#1670) — a
        // Contract, gated on the expand half's catalog, because releases
        // before it named them as their ON CONFLICT arbiter. 0014 widens the
        // usage purpose check for assistant turns, preserving earlier writes.
        // 0015 owns 0004's old org-unique drops as a post-retire contract.
        let kinds: Vec<&str> = super::FIXUPS
            .iter()
            .map(|(_, _, k)| match k {
                Kind::Safe => "safe",
                Kind::Contract { .. } => "contract",
                Kind::ContractUngated { .. } => "ungated",
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                "safe", "ungated", "safe", "safe", "safe", "safe", "safe", "safe", "safe", "safe",
                "safe", "contract", "safe", "contract"
            ]
        );
    }

    #[test]
    fn every_contract_names_a_catalog_hash() {
        // `after` is compared against `schema_migrations.catalog_hash`, so a
        // value that is not shaped like one of those can never match and the
        // fixup would refuse every store that has any history — a typo here is
        // a boot failure, not a weaker guard.
        for (name, _, kind) in super::FIXUPS {
            if let Kind::Contract { after } = kind {
                assert_eq!(after.len(), 64, "fixup {name}: not a sha256 hex digest");
                assert!(
                    after
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase()),
                    "fixup {name}: not lowercase hex"
                );
            }
        }
    }

    #[test]
    fn an_ungated_contract_must_say_why() {
        // The variant is a confession, not a shortcut. An empty reason would
        // make it indistinguishable from `Safe`.
        for (name, _, kind) in super::FIXUPS {
            if let Kind::ContractUngated { why } = kind {
                assert!(
                    why.len() > 40,
                    "fixup {name} is ungated without a real reason"
                );
            }
        }
    }
}
