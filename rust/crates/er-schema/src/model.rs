//! The S5 relation registry — framework types, closed vocabularies and the
//! `TableSpec` registry (`create_table_sql`), a port of the retired Python
//! `src/er/lake/model.py` validated against its golden dump
//! (`tests/model_registry_golden.json`, maintained since).

use std::collections::{BTreeMap, BTreeSet};

use crate::columns::{GOLDEN_LINEAGE_ATTRIBUTES, GOLDEN_SURVIVABLE_COLUMNS};

/// `lake.main` — the schema every relation materialises into (S5).
pub const SCHEMA_QUALIFIER: &str = "lake.main";

// The eight types S5 permits (fixed-size ARRAY is deliberately absent; DuckLake
// does not support it).
pub const VARCHAR: &str = "VARCHAR";
pub const BIGINT: &str = "BIGINT";
pub const DOUBLE: &str = "DOUBLE";
pub const BOOLEAN: &str = "BOOLEAN";
pub const DATE: &str = "DATE";
pub const TIMESTAMP: &str = "TIMESTAMP";
pub const JSON: &str = "JSON";
pub const LIST_VARCHAR: &str = "LIST(VARCHAR)";

pub const COLUMN_TYPES: [&str; 8] = [
    VARCHAR,
    BIGINT,
    DOUBLE,
    BOOLEAN,
    DATE,
    TIMESTAMP,
    JSON,
    LIST_VARCHAR,
];

#[must_use]
pub fn is_valid_type(type_: &str) -> bool {
    COLUMN_TYPES.contains(&type_)
}

/// The two — and only two — owners of a relation (S5.0, D14). `Ddl` relations are
/// created up front by [`create_table_sql`] and written into; `Stage` relations are
/// materialised whole by a pipeline stage's `CREATE TABLE AS SELECT` each run
/// (dbt-owned in the retired Python/dbt implementation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Ddl,
    Stage,
}

impl Owner {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Owner::Ddl => "ddl",
            Owner::Stage => "stage",
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SchemaError {
    #[error("{column}: {type_:?} is not one of the S5 types")]
    BadType { column: String, type_: String },
    #[error("{relation}: duplicate column")]
    DuplicateColumn { relation: String },
    #[error("{relation}: key column {column:?} is not a column")]
    KeyColumnMissing { relation: String, column: String },
    #[error("{relation}: enum column {column:?} is not a column")]
    EnumColumnMissing { relation: String, column: String },
    #[error("{relation}: stage-materialised; the DDL path must never issue DDL against it")]
    StageOwnedDdl { relation: String },
}

/// One column of a relation, in S5 declaration order. `NOT NULL` is the only
/// constraint DuckLake enforces; a default supplies values for omitted columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub r#type: String,
    pub nullable: bool,
    pub default: Option<String>,
}

impl Column {
    /// A column, rejecting a type outside the eight S5 types.
    pub fn new(
        name: impl Into<String>,
        type_: impl Into<String>,
        nullable: bool,
    ) -> Result<Self, SchemaError> {
        let name = name.into();
        let type_ = type_.into();
        if !is_valid_type(&type_) {
            return Err(SchemaError::BadType {
                column: name,
                type_,
            });
        }
        Ok(Self {
            name,
            r#type: type_,
            nullable,
            default: None,
        })
    }

    /// A `NOT NULL` column — the only constraint a generated statement may carry.
    pub fn not_null(
        name: impl Into<String>,
        type_: impl Into<String>,
    ) -> Result<Self, SchemaError> {
        Self::new(name, type_, false)
    }

    /// The column's DDL fragment, `NOT NULL` included when it applies. The
    /// registry's logical `LIST(VARCHAR)` renders as `VARCHAR[]` — the spelling
    /// DuckDB's DDL parser accepts (DESCRIBE reports it the same way; the
    /// entity-diff normalizes it back to the logical name).
    #[must_use]
    pub fn sql(&self) -> String {
        let ddl_type = if self.r#type == LIST_VARCHAR {
            "VARCHAR[]"
        } else {
            self.r#type.as_str()
        };
        let default = self
            .default
            .as_ref()
            .map(|expression| format!(" DEFAULT {expression}"))
            .unwrap_or_default();
        format!(
            "{} {ddl_type}{}{default}",
            self.name,
            if self.nullable { "" } else { " NOT NULL" }
        )
    }
}

/// A key S5.0 declares. DuckLake enforces only `NOT NULL`, so the key is honoured
/// by construction — `MERGE INTO` / the stage SQL's grouping — never by the store.
/// `columns` may be empty for a `where`-only at-most-one-row claim (no current
/// relation declares one; the retired `model_registry` did).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalKey {
    pub columns: Vec<String>,
    pub r#where: Option<String>,
}

/// One relation: owner, ordered columns, logical keys, `in {…}` domains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableSpec {
    pub name: String,
    pub owner: Owner,
    pub columns: Vec<Column>,
    pub keys: Vec<LogicalKey>,
    pub enums: BTreeMap<String, BTreeSet<String>>,
}

impl TableSpec {
    pub fn new(
        name: impl Into<String>,
        owner: Owner,
        columns: Vec<Column>,
        keys: Vec<LogicalKey>,
        enums: BTreeMap<String, BTreeSet<String>>,
    ) -> Result<Self, SchemaError> {
        let name = name.into();
        let names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        if unique.len() != names.len() {
            return Err(SchemaError::DuplicateColumn { relation: name });
        }
        for key in &keys {
            for column in &key.columns {
                if !names.contains(&column.as_str()) {
                    return Err(SchemaError::KeyColumnMissing {
                        relation: name,
                        column: column.clone(),
                    });
                }
            }
        }
        for column in enums.keys() {
            if !names.contains(&column.as_str()) {
                return Err(SchemaError::EnumColumnMissing {
                    relation: name,
                    column: column.clone(),
                });
            }
        }
        Ok(Self {
            name,
            owner,
            columns,
            keys,
            enums,
        })
    }

    #[must_use]
    pub fn column_names(&self) -> Vec<&str> {
        self.columns.iter().map(|c| c.name.as_str()).collect()
    }
}

// --------------------------------------------------------------------------- //
// closed vocabularies — every `in {…}` domain the S5 DDL declares
// --------------------------------------------------------------------------- //

/// The eleven promoted counters of S5.2 (a CLOSED, ordered set of typed
/// `run_stages` columns). `run_stages` builds its counter columns from this.
pub const PROMOTED_COUNTERS: [&str; 11] = [
    "rows_in",
    "rows_out",
    "candidate_pairs",
    "pairs_above_auto_merge",
    "entities_created",
    "entities_merged",
    "entities_split",
    "entities_retired",
    "edges_cut",
    "review_queue_added",
    "duration_ms",
];

/// The four relations carrying `rec_a_key < rec_b_key` (S5.0, D9).
pub const PAIR_RELATIONS: [&str; 4] = ["match_scores", "assertions", "review_queue", "cut_edges"];

pub const EVENT_TYPES: [&str; 7] = [
    "created",
    "member_added",
    "member_removed",
    "merged",
    "split",
    "retired",
    "edge_cut",
];
pub const ENTITY_STATUSES: [&str; 3] = ["active", "merged", "retired"];
pub const ASSERTION_KINDS: [&str; 2] = ["always", "never"];
pub const REVIEW_SUBJECT_TYPES: [&str; 2] = ["pair", "entity"];
pub const REVIEW_REASONS: [&str; 3] = ["gray_band", "never_unsatisfiable", "coherence"];
pub const REVIEW_STATUSES: [&str; 4] = ["open", "resolved_match", "resolved_no_match", "dismissed"];
pub const RUN_MODES: [&str; 8] = [
    "incremental",
    "full",
    "train",
    "init",
    "maintain",
    "reset",
    "correction_pass",
    "stage",
];
pub const RUN_STAGES: [&str; 11] = [
    "init",
    "ingest",
    "standardize",
    "train",
    "apply_staged",
    "match",
    "reconcile",
    "assemble",
    "finish",
    "maintain",
    "reset",
];
pub const RUN_STATUSES: [&str; 4] = ["running", "succeeded", "failed", "canceled"];
pub const REBUILD_REASONS: [&str; 6] = [
    "std_version_bump",
    "survivorship_version_bump",
    "correction_pass",
    "operator",
    "lexicon_change",
    "ignore_words_change",
];

// --------------------------------------------------------------------------- //
// the relations, in S5 declaration order (DDL-owned, then stage-materialised)
// --------------------------------------------------------------------------- //

/// The `CREATE TABLE IF NOT EXISTS` statement for a DDL-owned relation (S5.0);
/// pure text, `NOT NULL` the only constraint. Errors for a stage-materialised
/// relation — those are created whole by their stage's `CREATE TABLE AS SELECT`.
pub fn create_table_sql(spec: &TableSpec) -> Result<String, SchemaError> {
    if spec.owner != Owner::Ddl {
        return Err(SchemaError::StageOwnedDdl {
            relation: spec.name.clone(),
        });
    }
    let body = spec
        .columns
        .iter()
        .map(|c| format!("  {}", c.sql()))
        .collect::<Vec<_>>()
        .join(",\n");
    Ok(format!(
        "CREATE TABLE IF NOT EXISTS {SCHEMA_QUALIFIER}.{} (\n{body}\n);",
        spec.name
    ))
}

fn col(name: &str, type_: &str) -> Column {
    Column::new(name, type_, true).expect("valid S5 type")
}
fn nn(name: &str, type_: &str) -> Column {
    Column::not_null(name, type_).expect("valid S5 type")
}
fn key(cols: &[&str]) -> LogicalKey {
    LogicalKey {
        columns: cols.iter().map(|s| (*s).to_string()).collect(),
        r#where: None,
    }
}
fn key_where(cols: &[&str], filter: &str) -> LogicalKey {
    LogicalKey {
        columns: cols.iter().map(|s| (*s).to_string()).collect(),
        r#where: Some(filter.to_string()),
    }
}
fn enum_map(pairs: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
    pairs
        .iter()
        .map(|(column, values)| {
            (
                (*column).to_string(),
                values.iter().map(|v| (*v).to_string()).collect(),
            )
        })
        .collect()
}
fn tspec(
    name: &str,
    columns: Vec<Column>,
    keys: Vec<LogicalKey>,
    enums: BTreeMap<String, BTreeSet<String>>,
) -> TableSpec {
    TableSpec::new(name, Owner::Ddl, columns, keys, enums).expect("valid DDL spec")
}

fn ddl_specs() -> Vec<TableSpec> {
    let mut run_stages_cols = vec![
        nn("id", VARCHAR),
        nn("run_id", VARCHAR),
        nn("stage", VARCHAR),
        nn("seq", BIGINT),
        nn("status", VARCHAR),
        nn("started_at", TIMESTAMP),
        col("ended_at", TIMESTAMP),
        col("snapshot_start", BIGINT),
        col("snapshot_end", BIGINT),
    ];
    run_stages_cols.extend(PROMOTED_COUNTERS.iter().map(|p| col(p, BIGINT)));
    run_stages_cols.extend([
        col("counters", JSON),
        col("error_class", VARCHAR),
        col("error_detail", VARCHAR),
        nn("try_number", BIGINT),
        col("task_instance_id", VARCHAR),
        nn("created_at", TIMESTAMP),
        nn("updated_at", TIMESTAMP),
    ]);

    vec![
        tspec(
            "raw_records",
            vec![
                nn("id", VARCHAR),
                nn("source_system", VARCHAR),
                nn("source_record_id", VARCHAR),
                // Nullable: an S4.1.1 full-refresh tombstone row carries no payload.
                col("payload", JSON),
                nn("content_hash", VARCHAR),
                nn("is_deleted", BOOLEAN),
                col("deleted_at", TIMESTAMP),
                nn("ingest_batch_id", VARCHAR),
                nn("ingested_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![
                key(&["id"]),
                key(&["source_system", "source_record_id", "content_hash"]),
            ],
            BTreeMap::new(),
        ),
        tspec(
            "match_scores",
            vec![
                nn("id", VARCHAR),
                nn("rec_a_key", VARCHAR),
                nn("rec_b_key", VARCHAR),
                nn("match_probability", DOUBLE),
                nn("model_version", VARCHAR),
                nn("tf_snapshot_id", VARCHAR),
                nn("rec_a_content_hash", VARCHAR),
                nn("rec_b_content_hash", VARCHAR),
                nn("evidence", JSON),
                nn("is_active", BOOLEAN),
                col("invalidated_at", TIMESTAMP),
                col("invalidated_run_id", VARCHAR),
                nn("run_id", VARCHAR),
                nn("scored_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![
                key(&["id"]),
                key(&["rec_a_key", "rec_b_key", "model_version", "tf_snapshot_id"]),
            ],
            BTreeMap::new(),
        ),
        tspec(
            "scored_records",
            vec![
                nn("id", VARCHAR),
                nn("record_key", VARCHAR),
                nn("content_hash", VARCHAR),
                nn("model_version", VARCHAR),
                nn("tf_snapshot_id", VARCHAR),
                nn("run_id", VARCHAR),
                nn("scored_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["record_key"])],
            BTreeMap::new(),
        ),
        tspec(
            "metric_snapshots",
            vec![
                nn("id", VARCHAR),
                nn("run_id", VARCHAR),
                nn("captured_at", TIMESTAMP),
                nn("records", BIGINT),
                nn("entities", BIGINT),
                nn("duplicate_records", BIGINT),
                nn("duplicate_groups", BIGINT),
                nn("largest_group", BIGINT),
                nn("review_backlog", BIGINT),
                nn("auto_merge_pairs", BIGINT),
                nn("review_band_pairs", BIGINT),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["run_id"])],
            BTreeMap::new(),
        ),
        // Every SQL execution in a run (telemetry P13). The durable, unsampled
        // copy of what the spans carry: the spans are sampled and expire, this
        // is queryable with SQL forever and is what a cost roll-up joins.
        tspec(
            "statement_executions",
            vec![
                nn("id", VARCHAR),
                nn("run_id", VARCHAR),
                nn("stage", VARCHAR),
                nn("seq", BIGINT),
                nn("statement", VARCHAR),
                nn("kind", VARCHAR),
                nn("store", VARCHAR),
                col("relation", VARCHAR),
                nn("duration_ms", BIGINT),
                col("row_count", BIGINT),
                nn("outcome", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["run_id", "stage", "seq"])],
            BTreeMap::new(),
        ),
        // Per-source duplicate attribution (O7b-2), beside the corpus-wide
        // snapshot it is assembled with.
        tspec(
            "metric_snapshot_sources",
            vec![
                nn("id", VARCHAR),
                nn("run_id", VARCHAR),
                nn("source_system", VARCHAR),
                nn("captured_at", TIMESTAMP),
                nn("records", BIGINT),
                nn("duplicate_records", BIGINT),
                nn("contributed_groups", BIGINT),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["run_id", "source_system"])],
            BTreeMap::new(),
        ),
        // The dataset profiler's three tables. Declared here as well as in
        // entities/ because THIS registry is what runs: `create_ddl_table`
        // builds every lake table from `all_specs()`, not from the generated
        // DDL, and the declared-names gates read the registry too. An entity
        // regenerated without a matching entry here passes `er-entity verify`
        // and then fails in a lake test with a binder error naming the column
        // it cannot find.
        tspec(
            "profile_runs",
            vec![
                nn("id", VARCHAR),
                nn("subject", VARCHAR),
                nn("source_system", VARCHAR),
                nn("snapshot", BIGINT),
                nn("tier", BIGINT),
                col("ingest_batch_id", VARCHAR),
                nn("corpus_digest", VARCHAR),
                nn("row_count", BIGINT),
                nn("column_count", BIGINT),
                col("config_hash", VARCHAR),
                col("model_version", VARCHAR),
                nn("sampled", BOOLEAN),
                col("sample_proportion", DOUBLE),
                col("sample_seed", BIGINT),
                nn("duration_ms", BIGINT),
                nn("captured_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![
                key(&["id"]),
                key(&["subject", "source_system", "corpus_digest", "tier"]),
            ],
            BTreeMap::new(),
        ),
        tspec(
            "column_profiles",
            vec![
                nn("id", VARCHAR),
                nn("profile_run_id", VARCHAR),
                nn("column_name", VARCHAR),
                nn("row_count", BIGINT),
                nn("total_row_count", BIGINT),
                nn("non_null_count", BIGINT),
                nn("blank_count", BIGINT),
                nn("distinct_approx", BIGINT),
                col("distinct_exact", BIGINT),
                col("distinct_normalized", BIGINT),
                col("len_min", BIGINT),
                col("len_max", BIGINT),
                col("len_avg", DOUBLE),
                col("len_p50", BIGINT),
                col("len_p95", BIGINT),
                col("lex_min", VARCHAR),
                col("lex_max", VARCHAR),
                col("num_min", DOUBLE),
                col("num_max", DOUBLE),
                col("num_avg", DOUBLE),
                col("num_std", DOUBLE),
                nn("cast_bigint", BIGINT),
                nn("cast_double", BIGINT),
                nn("cast_date", BIGINT),
                nn("cast_timestamp", BIGINT),
                nn("cast_boolean", BIGINT),
                col("entropy_bits", DOUBLE),
                col("top_values", JSON),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["profile_run_id", "column_name"])],
            BTreeMap::new(),
        ),
        tspec(
            "candidate_keys",
            vec![
                nn("id", VARCHAR),
                nn("profile_run_id", VARCHAR),
                nn("key_columns", VARCHAR),
                nn("row_count", BIGINT),
                nn("covered_rows", BIGINT),
                nn("distinct_values", BIGINT),
                nn("expected_pairs", BIGINT),
                nn("largest_block_pairs", BIGINT),
                nn("largest_block_rows", BIGINT),
                nn("entropy_bits", DOUBLE),
                nn("pair_loss_from_nulls", DOUBLE),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["profile_run_id", "key_columns"])],
            BTreeMap::new(),
        ),
        tspec(
            "profile_findings",
            vec![
                nn("id", VARCHAR),
                nn("profile_run_id", VARCHAR),
                nn("code", VARCHAR),
                nn("column_name", VARCHAR),
                nn("severity", VARCHAR),
                nn("message", VARCHAR),
                col("detail", JSON),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![
                key(&["id"]),
                key(&["profile_run_id", "code", "column_name"]),
            ],
            BTreeMap::new(),
        ),
        tspec(
            "record_qualities",
            vec![
                nn("id", VARCHAR),
                nn("record_key", VARCHAR),
                nn("score", DOUBLE),
                nn("completeness", DOUBLE),
                col("validity", DOUBLE),
                col("freshness", DOUBLE),
                nn("run_id", VARCHAR),
                nn("scored_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["record_key"])],
            BTreeMap::new(),
        ),
        tspec(
            "entity_membership",
            vec![
                nn("id", VARCHAR),
                nn("source_system", VARCHAR),
                nn("source_record_id", VARCHAR),
                nn("record_key", VARCHAR),
                nn("entity_id", VARCHAR),
                nn("assigned_at", TIMESTAMP),
                nn("run_id", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["source_system", "source_record_id"])],
            BTreeMap::new(),
        ),
        tspec(
            "entities",
            vec![
                nn("id", VARCHAR),
                nn("status", VARCHAR),
                col("merged_into", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
                nn("created_run_id", VARCHAR),
                nn("updated_run_id", VARCHAR),
            ],
            vec![key(&["id"])],
            enum_map(&[("status", &ENTITY_STATUSES[..])]),
        ),
        tspec(
            "entity_events",
            vec![
                nn("id", VARCHAR),
                nn("seq", BIGINT),
                nn("run_id", VARCHAR),
                nn("entity_id", VARCHAR),
                nn("event_type", VARCHAR),
                nn("details", JSON),
                nn("details_hash", VARCHAR),
                nn("occurred_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![
                key(&["id"]),
                key(&["run_id", "entity_id", "event_type", "details_hash"]),
            ],
            enum_map(&[("event_type", &EVENT_TYPES[..])]),
        ),
        tspec(
            "assertions",
            vec![
                nn("id", VARCHAR),
                nn("rec_a_key", VARCHAR),
                nn("rec_b_key", VARCHAR),
                nn("kind", VARCHAR),
                nn("active", BOOLEAN),
                nn("created_by", VARCHAR),
                nn("created_at", TIMESTAMP),
                col("retracted_by", VARCHAR),
                col("retracted_at", TIMESTAMP),
                col("note", VARCHAR),
                nn("updated_at", TIMESTAMP),
            ],
            vec![
                key(&["id"]),
                key_where(&["rec_a_key", "rec_b_key"], "active"),
            ],
            enum_map(&[("kind", &ASSERTION_KINDS[..])]),
        ),
        tspec(
            "review_queue",
            vec![
                nn("id", VARCHAR),
                nn("subject_type", VARCHAR),
                col("rec_a_key", VARCHAR),
                col("rec_b_key", VARCHAR),
                col("entity_id", VARCHAR),
                nn("reason", VARCHAR),
                col("match_probability", DOUBLE),
                col("waterfall", JSON),
                nn("status", VARCHAR),
                nn("first_seen_run_id", VARCHAR),
                nn("last_seen_run_id", VARCHAR),
                col("resolved_by", VARCHAR),
                col("resolved_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![
                key(&["id"]),
                key(&["rec_a_key", "rec_b_key", "reason"]),
                key_where(
                    &[
                        "subject_type",
                        "rec_a_key",
                        "rec_b_key",
                        "entity_id",
                        "reason",
                    ],
                    "status='open'",
                ),
            ],
            enum_map(&[
                ("subject_type", &REVIEW_SUBJECT_TYPES[..]),
                ("reason", &REVIEW_REASONS[..]),
                ("status", &REVIEW_STATUSES[..]),
            ]),
        ),
        // RESERVED (parity-roadmap PR 1.3c): no writer exists yet. Cuts are
        // rederived in memory from `assertions` each reconcile and surfaced via
        // `review_queue` (`never_unsatisfiable`); this relation's NOT NULL
        // `match_probability` and release lifecycle are held for the future
        // relational-cut feature, with the paired `edge_cut` event emission.
        // (`model_registry`/`tf_lookup` were retired instead: the trained model
        // and its TF snapshot are file artifacts — settings JSON + the tf CSV
        // `export_tf_snapshot` writes — keyed by the org env and the `runs` row.)
        tspec(
            "cut_edges",
            vec![
                nn("cut_id", VARCHAR),
                nn("rec_a_key", VARCHAR),
                nn("rec_b_key", VARCHAR),
                nn("match_probability", DOUBLE),
                col("model_version", VARCHAR),
                col("tf_snapshot_id", VARCHAR),
                nn("assertion_id", VARCHAR),
                nn("active", BOOLEAN),
                nn("cut_run_id", VARCHAR),
                nn("cut_at", TIMESTAMP),
                col("released_run_id", VARCHAR),
                col("released_at", TIMESTAMP),
            ],
            vec![
                key(&["cut_id"]),
                key_where(&["rec_a_key", "rec_b_key"], "active"),
            ],
            BTreeMap::new(),
        ),
        tspec(
            "runs",
            vec![
                nn("id", VARCHAR),
                nn("tenant", VARCHAR),
                nn("mode", VARCHAR),
                nn("status", VARCHAR),
                nn("started_at", TIMESTAMP),
                col("ended_at", TIMESTAMP),
                nn("config_hash", VARCHAR),
                col("model_version", VARCHAR),
                col("tf_snapshot_id", VARCHAR),
                col("resolved_ensemble", JSON),
                nn("std_version", VARCHAR),
                nn("survivorship_version", VARCHAR),
                col("lexicon_hash", VARCHAR),
                col("ignore_words_hash", VARCHAR),
                nn("code_version", VARCHAR),
                col("rebuild_reason", VARCHAR),
                col("snapshot_start", BIGINT),
                col("snapshot_end", BIGINT),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"])],
            enum_map(&[
                ("mode", &RUN_MODES[..]),
                ("status", &RUN_STATUSES[..]),
                ("rebuild_reason", &REBUILD_REASONS[..]),
            ]),
        ),
        // The per-stage ledger (batch-orchestration-design §4.3): one row per try
        // of one stage of one run, written by the pod before its first lake commit
        // and finished as its last dedicated commit. Mirrors entities/run_stage —
        // `registry_matches_entities` byte-compares the rendered DDL of the two.
        tspec(
            "run_stages",
            run_stages_cols,
            vec![key(&["id"]), key(&["run_id", "stage", "try_number"])],
            enum_map(&[("stage", &RUN_STAGES[..]), ("status", &RUN_STATUSES[..])]),
        ),
        tspec(
            "ingest_batches",
            vec![
                nn("id", VARCHAR),
                nn("run_id", VARCHAR),
                nn("source_system", VARCHAR),
                nn("path", VARCHAR),
                nn("new_count", BIGINT),
                nn("changed_count", BIGINT),
                nn("unchanged_count", BIGINT),
                nn("tombstone_count", BIGINT),
                nn("resurrected_count", BIGINT),
                nn("full_refresh_keys", BOOLEAN),
                // Screening (E9b): how the delivery's records landed against
                // the corpus. NULLABLE on purpose — the verdicts are what the
                // MATCH stage decides, and the receipt is written during
                // ingest, so a run that scores nothing leaves them unset.
                // NULL means "not screened"; 0 means "screened, none matched".
                col("matched_count", BIGINT),
                col("review_count", BIGINT),
                col("unmatched_count", BIGINT),
                col("screened_at", TIMESTAMP),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"])],
            BTreeMap::new(),
        ),
        // Retired with the dbt-era incremental design: `er_standardize_work`
        // and `er_touched_entities` journalled pending work and touched entities
        // for delta standardize/assemble passes, but both stages are now
        // unconditional `drop` + CTAS full rebuilds, which makes the journals
        // (and S4.6's explicit reap step) unnecessary. `nickname_variants` is
        // deliberately NOT a lake relation: the lexicon is a per-org CSV
        // (`ER_LEXICON_PATH`, rewritten whole by `PUT /lexicon`) seeded into a
        // three-column session table each run — determinism-safe by design.
        // Steward golden field overrides (mass-update): one latest-wins row per
        // (entity_id, attribute); `value` NULL means the steward cleared the
        // field. Applied as a post-assembly UPDATE over golden_records, so an
        // empty table is a byte-exact no-op (the determinism contract holds).
        tspec(
            "golden_overrides",
            vec![
                nn("id", VARCHAR),
                nn("entity_id", VARCHAR),
                nn("attribute", VARCHAR),
                col("value", VARCHAR),
                nn("created_by", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("source_action_id", VARCHAR),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["entity_id", "attribute"])],
            BTreeMap::new(),
        ),
        // Steward RECORD-keyed golden field overrides (the review merge
        // dialog): one latest-wins row per (record_key, attribute); `value`
        // NULL means the steward cleared the field. Keyed by record because a
        // merge's entity id is minted at reconcile — the assemble-time UPDATEs
        // resolve each record to its CURRENT entity through entity_membership,
        // so the choice lands on the entity the merge produced. Applied after
        // the entity-keyed pass, so a dialog choice wins over a mass-update
        // one; an empty table is a byte-exact no-op (the determinism contract
        // holds).
        tspec(
            "golden_record_overrides",
            vec![
                nn("id", VARCHAR),
                nn("record_key", VARCHAR),
                nn("attribute", VARCHAR),
                col("value", VARCHAR),
                nn("created_by", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("source_action_id", VARCHAR),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["record_key", "attribute"])],
            BTreeMap::new(),
        ),
        // Steward record overlays (PR 1.3): protect/suppress one record. One
        // latest-wins active row per (record_key, kind). `suppress` drops the
        // record from reconcile clustering; `delete` (spec 2.9) does the same
        // and additionally stops the cell-data read lane from serving it, with
        // an active `protect` winning over it; `protect` forces it master on
        // the read path. Loaded only when the table exists, so an empty/absent
        // overlay is a byte-exact no-op (the determinism contract holds).
        tspec(
            "record_overlays",
            vec![
                nn("id", VARCHAR),
                nn("record_key", VARCHAR),
                nn("kind", VARCHAR),
                nn("active", BOOLEAN),
                nn("created_by", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("source_action_id", VARCHAR),
                col("retracted_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["record_key", "kind"])],
            BTreeMap::new(),
        ),
        // Steward verification flags (spec 2.9): a row or a single cell a
        // steward confirmed correct. One latest-wins active row per
        // (record_key, attribute), a NULL attribute marking the whole row.
        // Read-side metadata only — verification never changes clustering, so
        // an empty/absent table is a byte-exact no-op.
        tspec(
            "record_verifications",
            vec![
                nn("id", VARCHAR),
                nn("record_key", VARCHAR),
                col("attribute", VARCHAR),
                nn("active", BOOLEAN),
                nn("created_by", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("source_action_id", VARCHAR),
                col("retracted_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["record_key", "attribute"])],
            BTreeMap::new(),
        ),
        // The lake's schema ledger: one row per DDL statement the reconciler
        // applied, plus a `verified` row per catalog version it found current.
        // Mirrors `entities/lake_schema_migration`; the reconciler (er-entity-diff)
        // writes it through the generated statement, never by hand.
        tspec(
            "schema_migrations",
            vec![
                nn("id", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
                nn("catalog_hash", VARCHAR),
                nn("kind", VARCHAR),
                col("relation", VARCHAR),
                col("statement", VARCHAR),
                nn("applied_by", VARCHAR),
                col("snapshot_id", BIGINT),
            ],
            vec![key(&["id"])],
            BTreeMap::new(),
        ),
    ]
}

/// The standardized payload S5 declares once for `int_std_records` (which
/// prefixes `record_key`); the standardize stage's `stg_records` CTE produces
/// the same columns.
fn std_payload() -> Vec<Column> {
    vec![
        nn("source_system", VARCHAR),
        nn("source_record_id", VARCHAR),
        nn("content_hash", VARCHAR),
        nn("std_version", VARCHAR),
        col("given_name", VARCHAR),
        col("family_name", VARCHAR),
        nn("name_variants", LIST_VARCHAR),
        col("email", VARCHAR),
        col("email_valid", BOOLEAN),
        col("phone_e164", VARCHAR),
        col("phone_valid", BOOLEAN),
        col("addr_number", VARCHAR),
        col("addr_street", VARCHAR),
        col("addr_unit", VARCHAR),
        col("addr_city", VARCHAR),
        col("addr_region", VARCHAR),
        col("addr_postal", VARCHAR),
        col("birth_date", DATE),
        col("metadata", JSON),
        col("updated_at_source", TIMESTAMP),
        nn("ingest_batch_id", VARCHAR),
        nn("ingested_at", TIMESTAMP),
    ]
}

/// `golden_records`' survivable columns: names from `columns.rs`, types from the
/// std payload (never re-listed), all nullable.
fn golden_survivable() -> Vec<Column> {
    let payload = std_payload();
    GOLDEN_SURVIVABLE_COLUMNS
        .iter()
        .map(|name| {
            let type_ = payload
                .iter()
                .find(|c| c.name == *name)
                .expect("survivable column is in the std payload")
                .r#type
                .clone();
            Column::new(*name, type_, true).expect("valid type")
        })
        .collect()
}

/// The standardized payload for the ACCOUNT entity type (the Account analogue of
/// [`std_payload`]): the same structural columns, the Account canonical attributes
/// in place of the person ones. `acct_int_std_records` prefixes `record_key`;
/// the person payload is untouched.
fn acct_std_payload() -> Vec<Column> {
    vec![
        nn("source_system", VARCHAR),
        nn("source_record_id", VARCHAR),
        nn("content_hash", VARCHAR),
        nn("std_version", VARCHAR),
        col("company_name", VARCHAR),
        col("company_name_norm", VARCHAR),
        nn("company_variants", LIST_VARCHAR),
        col("domain", VARCHAR),
        col("domain_norm", VARCHAR),
        col("phone_e164", VARCHAR),
        col("phone_valid", BOOLEAN),
        col("addr_street", VARCHAR),
        col("addr_city", VARCHAR),
        col("addr_region", VARCHAR),
        col("addr_postal", VARCHAR),
        col("metadata", JSON),
        col("updated_at_source", TIMESTAMP),
        nn("ingest_batch_id", VARCHAR),
        nn("ingested_at", TIMESTAMP),
    ]
}

/// The `int_std_records` columns for an entity type: `record_key` plus the
/// standardized payload a tenant config's blocking / comparison SQL reads
/// (person via `std_payload`, account via `acct_std_payload`). This is the
/// single source for the publish-time config-reference check (`er-server`'s
/// `config_check`), so there is no hand-maintained duplicate to drift.
#[must_use]
pub fn int_std_record_columns(account: bool) -> Vec<Column> {
    let mut cols = vec![nn("id", VARCHAR), nn("record_key", VARCHAR)];
    cols.extend(if account {
        acct_std_payload()
    } else {
        std_payload()
    });
    cols.extend([nn("created_at", TIMESTAMP), nn("updated_at", TIMESTAMP)]);
    cols
}

/// The Account `golden_records` survivable columns (the Account analogue of
/// [`golden_survivable`]): the raw canonical Account attributes, all nullable,
/// types from the Account std payload.
fn acct_golden_survivable() -> Vec<Column> {
    const ACCT_SURVIVABLE: [&str; 7] = [
        "company_name",
        "domain",
        "phone_e164",
        "addr_street",
        "addr_city",
        "addr_region",
        "addr_postal",
    ];
    let payload = acct_std_payload();
    ACCT_SURVIVABLE
        .iter()
        .map(|name| {
            let type_ = payload
                .iter()
                .find(|c| c.name == *name)
                .expect("survivable column is in the account std payload")
                .r#type
                .clone();
            Column::new(*name, type_, true).expect("valid type")
        })
        .collect()
}

/// The stage-materialised relations: each is created whole by a pipeline stage's
/// `CREATE TABLE AS SELECT`. In the retired Python/dbt implementation these were
/// the dbt models; `stg_records` and `int_blocking_keys` died with it (the stg
/// projection is now a CTE inside `int_std_records_sql`, blocking keys are
/// runtime SQL from the trained settings) and are no longer declared.
fn stage_specs() -> Vec<TableSpec> {
    let sspec = |name: &str, columns, keys, enums| {
        TableSpec::new(name, Owner::Stage, columns, keys, enums).expect("valid stage spec")
    };

    let int_std_cols = int_std_record_columns(false);

    let mut golden_cols = vec![nn("id", VARCHAR)];
    golden_cols.extend(golden_survivable());
    golden_cols.extend([
        col("metadata", JSON),
        nn("survivorship_version", VARCHAR),
        nn("assembled_at", TIMESTAMP),
        nn("created_at", TIMESTAMP),
        nn("updated_at", TIMESTAMP),
    ]);

    // The parallel Account entity-type relations (1.1a). Same shapes as the
    // person std/golden relations, over the Account attributes. Account records
    // share the entity-agnostic DDL tables (raw_records, match_scores, entities,
    // …); only these standardized/golden projections are entity-specific.
    let acct_int_std_cols = int_std_record_columns(true);

    let mut acct_golden_cols = vec![nn("id", VARCHAR)];
    acct_golden_cols.extend(acct_golden_survivable());
    acct_golden_cols.extend([
        col("metadata", JSON),
        nn("survivorship_version", VARCHAR),
        nn("assembled_at", TIMESTAMP),
        nn("created_at", TIMESTAMP),
        nn("updated_at", TIMESTAMP),
    ]);

    vec![
        sspec(
            "int_std_records",
            int_std_cols,
            vec![key(&["id"]), key(&["record_key"])],
            BTreeMap::new(),
        ),
        sspec(
            "golden_records",
            golden_cols,
            vec![key(&["id"])],
            BTreeMap::new(),
        ),
        sspec(
            "golden_lineage",
            vec![
                nn("id", VARCHAR),
                nn("entity_id", VARCHAR),
                nn("attribute", VARCHAR),
                nn("record_key", VARCHAR),
                nn("source_system", VARCHAR),
                nn("source_record_id", VARCHAR),
                nn("rule", VARCHAR),
                nn("survivorship_version", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["entity_id", "attribute"])],
            enum_map(&[("attribute", GOLDEN_LINEAGE_ATTRIBUTES.as_slice())]),
        ),
        // (`golden_display`/`acct_golden_display` were retired: no producer was
        // ever built, no formatting spec exists, and the shipped substitute is
        // raw golden columns formatted client-side + the inline ILIKE search in
        // the golden read statements. Re-adding is one entity.yaml away.)
        // --- Account entity-type relations (1.1a) ---
        sspec(
            "acct_int_std_records",
            acct_int_std_cols,
            vec![key(&["id"]), key(&["record_key"])],
            BTreeMap::new(),
        ),
        sspec(
            "acct_golden_records",
            acct_golden_cols,
            vec![key(&["id"])],
            BTreeMap::new(),
        ),
        sspec(
            "acct_golden_lineage",
            vec![
                nn("id", VARCHAR),
                nn("entity_id", VARCHAR),
                nn("attribute", VARCHAR),
                nn("record_key", VARCHAR),
                nn("source_system", VARCHAR),
                nn("source_record_id", VARCHAR),
                nn("rule", VARCHAR),
                nn("survivorship_version", VARCHAR),
                nn("created_at", TIMESTAMP),
                nn("updated_at", TIMESTAMP),
            ],
            vec![key(&["id"]), key(&["entity_id", "attribute"])],
            enum_map(&[(
                "attribute",
                ["address", "company_name", "domain", "phone_e164"].as_slice(),
            )]),
        ),
    ]
}

/// Every relation of S5, in declaration order (DDL specs then stage specs).
#[must_use]
pub fn all_specs() -> Vec<TableSpec> {
    let mut specs = ddl_specs();
    specs.extend(stage_specs());
    specs
}

/// The DDL-owned relation names, in declaration order.
#[must_use]
pub fn ddl_owned() -> Vec<String> {
    all_specs()
        .into_iter()
        .filter(|s| s.owner == Owner::Ddl)
        .map(|s| s.name)
        .collect()
}

/// The stage-materialised relation names, in declaration order.
#[must_use]
pub fn stage_owned() -> Vec<String> {
    all_specs()
        .into_iter()
        .filter(|s| s.owner == Owner::Stage)
        .map(|s| s.name)
        .collect()
}

/// The logical keys S5.0 declares for `relation`, or `None` if not a relation.
#[must_use]
pub fn logical_key(relation: &str) -> Option<Vec<LogicalKey>> {
    all_specs()
        .into_iter()
        .find(|s| s.name == relation)
        .map(|s| s.keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_and_column_sql() {
        assert_eq!(COLUMN_TYPES.len(), 8);
        assert!(is_valid_type("VARCHAR") && is_valid_type("LIST(VARCHAR)"));
        assert!(!is_valid_type("ARRAY"));
        assert_eq!(
            Column::not_null("x", VARCHAR).unwrap().sql(),
            "x VARCHAR NOT NULL"
        );
        assert_eq!(Column::new("y", JSON, true).unwrap().sql(), "y JSON");
        assert!(matches!(
            Column::new("z", "INT", true),
            Err(SchemaError::BadType { .. })
        ));
    }

    #[test]
    fn owner_spellings() {
        assert_eq!(Owner::Ddl.as_str(), "ddl");
        assert_eq!(Owner::Stage.as_str(), "stage");
    }

    #[test]
    fn tablespec_validation() {
        let col = |n: &str| Column::new(n, VARCHAR, true).unwrap();
        // Happy path.
        let spec = TableSpec::new(
            "t",
            Owner::Ddl,
            vec![col("a"), col("b")],
            vec![LogicalKey {
                columns: vec!["a".into()],
                r#where: None,
            }],
            BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(spec.column_names(), vec!["a", "b"]);
        // Duplicate column.
        assert!(matches!(
            TableSpec::new(
                "t",
                Owner::Ddl,
                vec![col("a"), col("a")],
                vec![],
                BTreeMap::new()
            ),
            Err(SchemaError::DuplicateColumn { .. })
        ));
        // Key column not present.
        assert!(matches!(
            TableSpec::new(
                "t",
                Owner::Ddl,
                vec![col("a")],
                vec![LogicalKey {
                    columns: vec!["missing".into()],
                    r#where: None
                }],
                BTreeMap::new(),
            ),
            Err(SchemaError::KeyColumnMissing { .. })
        ));
        // Enum column not present.
        let mut enums = BTreeMap::new();
        enums.insert("nope".to_string(), BTreeSet::from(["x".to_string()]));
        assert!(matches!(
            TableSpec::new("t", Owner::Ddl, vec![col("a")], vec![], enums),
            Err(SchemaError::EnumColumnMissing { .. })
        ));
    }

    #[test]
    fn vocabulary_sizes_and_order() {
        assert_eq!(PROMOTED_COUNTERS.len(), 11);
        assert_eq!(PROMOTED_COUNTERS[0], "rows_in");
        assert_eq!(PROMOTED_COUNTERS[10], "duration_ms");
        assert_eq!(PAIR_RELATIONS.len(), 4);
        assert_eq!(EVENT_TYPES.len(), 7);
        assert_eq!(ENTITY_STATUSES.len(), 3);
        assert_eq!(ASSERTION_KINDS.len(), 2);
        assert_eq!(REVIEW_REASONS.len(), 3);
        assert_eq!(REVIEW_STATUSES.len(), 4);
        assert_eq!(RUN_MODES.len(), 8);
        assert_eq!(RUN_STAGES.len(), 11);
        assert_eq!(RUN_STATUSES.len(), 4);
        assert_eq!(REBUILD_REASONS.len(), 6);
        assert!(EVENT_TYPES.contains(&"edge_cut"));
        assert!(RUN_STAGES.contains(&"reconcile"));
    }
}
