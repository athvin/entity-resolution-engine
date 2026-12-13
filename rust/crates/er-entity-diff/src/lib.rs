//! `er-entity-diff` — does the live store match the entity catalog?
//!
//! The desired state is the catalog; the actual state is read from the live store
//! into the same `(name, type, nullable, default)` shape (Postgres via `information_schema`,
//! DuckLake via `duckdb`'s `information_schema`), and the comparison is column by
//! column in declaration order. Each difference is classified safe (a plan can
//! auto-apply it) or breaking (it needs an explicit, human-written migration).

mod lake;
mod migrate;
mod postgres;
mod reconcile;
mod revision;

pub use lake::{attach_lake, read_lake_columns};
pub use migrate::{
    MigrationPlan, Mutation, MutationKind, MutationPhase, Planned, plan_migration,
    plan_postgres_migration,
};
pub use postgres::{
    LivePostgresIndex, normalize_postgres_index_definition, read_postgres_columns,
    read_postgres_schema,
};
pub use reconcile::{
    ReconcileError, Reconciled, lake_relations, ledger_kind, reconcile_lake, reconcile_postgres,
};
pub use revision::{RevisionDiff, diff_catalogs};

use er_entity_spec::{Catalog, Column, Entity, SpecError, Store};
use sha2::{Digest, Sha256};

/// One column as the live store reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveColumn {
    /// The column name.
    pub name: String,
    /// The store's type, normalised to the entity vocabulary's spelling
    /// (`timestamp with time zone` -> `timestamptz`, etc.).
    pub type_name: String,
    /// Whether the column admits NULL.
    pub nullable: bool,
    /// The normalized SQL default expression, or `None` when inserts must supply a value.
    pub default: Option<String>,
}

impl LiveColumn {
    /// Whether inserts may omit the column because the store supplies a value.
    #[must_use]
    pub fn has_default(&self) -> bool {
        self.default.is_some()
    }
}

/// The live Postgres shape, including history triggers that column introspection
/// cannot see. Trigger names are stored by their companion relation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LivePostgres {
    /// Columns by bare relation, in ordinal order.
    pub columns: std::collections::BTreeMap<String, Vec<LiveColumn>>,
    /// Companions whose required `er_history` trigger exists and is enabled.
    pub history_triggers: std::collections::BTreeSet<String>,
    /// Secondary and constraint-backed indexes by index name.
    pub indexes: std::collections::BTreeMap<String, LivePostgresIndex>,
    /// Single-column CHECK and FOREIGN KEY constraints as
    /// `(relation, column, contype)`, matching the baseline's parity rule.
    pub constraints: std::collections::BTreeSet<(String, String, String)>,
}

/// How severe a difference is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// A plan can auto-apply it (add a nullable column, create a table).
    Safe,
    /// It needs an explicit migration (drop/rename/retype/loosen a key).
    Breaking,
    /// The live store carries a column the catalog does not declare: the store
    /// is AHEAD of this catalog (an image rollback across an additive change,
    /// or an operator's extra column). Never dropped; tolerated when old-code
    /// inserts can still satisfy it. Reported so an operator can see it.
    Ahead,
}

/// One catalog-vs-live difference for a relation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffItem {
    /// The store-qualified relation (`public.jobs`).
    pub relation: String,
    /// The severity.
    pub severity: Severity,
    /// A one-line `live -> declared` explanation.
    pub message: String,
}

/// The canonical type a Postgres entity column should have in the live store.
fn expected_pg_type(col: &er_entity_spec::Column) -> &'static str {
    col.col_type.postgres_type()
}

fn default_text(default: Option<&str>) -> &str {
    default.unwrap_or("<none>")
}

fn normalize_default(expression: &str) -> String {
    fn top_level_cast(expression: &str) -> Option<usize> {
        let bytes = expression.as_bytes();
        let mut quote = None;
        let mut depth = 0_u32;
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if let Some(delimiter) = quote {
                if byte == delimiter {
                    if bytes.get(index + 1) == Some(&delimiter) {
                        index += 2;
                        continue;
                    }
                    quote = None;
                }
            } else {
                match byte {
                    b'\'' | b'"' => quote = Some(byte),
                    b'(' => depth += 1,
                    b')' => depth = depth.saturating_sub(1),
                    b':' if depth == 0 && bytes.get(index + 1) == Some(&b':') => {
                        return Some(index);
                    }
                    _ => {}
                }
            }
            index += 1;
        }
        None
    }

    fn enclosing_parentheses(expression: &str) -> Option<&str> {
        if !expression.starts_with('(') {
            return None;
        }
        let bytes = expression.as_bytes();
        let mut quote = None;
        let mut depth = 0_u32;
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if let Some(delimiter) = quote {
                if byte == delimiter {
                    if bytes.get(index + 1) == Some(&delimiter) {
                        index += 2;
                        continue;
                    }
                    quote = None;
                }
            } else {
                match byte {
                    b'\'' | b'"' => quote = Some(byte),
                    b'(' => depth += 1,
                    b')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return (index == expression.len() - 1).then(|| &expression[1..index]);
                        }
                    }
                    _ => {}
                }
            }
            index += 1;
        }
        None
    }

    let mut current = expression.trim();
    loop {
        let without_cast =
            top_level_cast(current).map_or(current, |index| current[..index].trim_end());
        let Some(inner) = enclosing_parentheses(without_cast) else {
            return without_cast.trim().to_string();
        };
        current = inner.trim();
    }
}

/// The catalog's schema version for one store: the sha256 of the generated DDL
/// of every entity in that store, in relation order. Two commits whose entities
/// render the same DDL have the same version; any column, type, index or
/// constraint change moves it. This is what the `schema_migrations` ledgers
/// record, so "behind" and "ahead" are a comparison of hashes rather than of
/// file names, and a store carries no sequence number that two branches could
/// both claim.
#[must_use]
pub fn catalog_hash(catalog: &Catalog, store: Store) -> String {
    let mut entities = catalog.for_store(store);
    entities.sort_by(|a, b| a.relation.cmp(&b.relation));
    let mut hasher = Sha256::new();
    for entity in entities {
        let ddl = match store {
            Store::Duckdb => er_entity_gen::emit_lake_ddl(entity).unwrap_or_default(),
            Store::Postgres => er_entity_gen::emit_postgres_ddl(entity).unwrap_or_default(),
        };
        hasher.update(entity.relation.as_bytes());
        hasher.update(b"\0");
        hasher.update(ddl.as_bytes());
        hasher.update(b"\0");
    }
    hex::encode(hasher.finalize())
}

/// The catalog restricted to one store, minus the relations in `skip`. The lake
/// reconciler uses it to leave stage-materialised relations alone: a `Stage`
/// relation is rebuilt whole by `CREATE OR REPLACE TABLE ... AS SELECT` on every
/// run, so its live shape is whatever the last run's engine produced (no `NOT
/// NULL`, the previous column set) and the next run corrects it; only `Ddl`
/// relations are created up front and need `ADD COLUMN`.
///
/// # Errors
/// The filtered set fails `Catalog::from_entities` (a reference to a skipped
/// relation — none in practice, since lake entities carry no references).
pub fn catalog_without(
    catalog: &Catalog,
    store: Store,
    skip: &std::collections::BTreeSet<String>,
) -> Result<Catalog, SpecError> {
    Catalog::from_entities(
        catalog
            .for_store(store)
            .into_iter()
            .filter(|e| !skip.contains(&e.relation))
            .cloned()
            .collect(),
    )
}

/// The Postgres relations a live read should cover for this catalog: every
/// declared relation plus the `<relation>_history` companion of each
/// `history: true` entity (generated columns and trigger checked by the differ).
#[must_use]
pub fn postgres_relations(catalog: &Catalog) -> Vec<String> {
    let mut relations = Vec::new();
    for entity in catalog.for_store(Store::Postgres) {
        relations.push(entity.relation.clone());
        if entity.generate.history {
            relations.push(format!("{}_history", entity.relation));
        }
    }
    relations
}

/// Compare one store's catalog entities to the live columns read from that store.
/// `live` maps a bare relation name to its columns in ordinal order.
#[must_use]
pub fn diff_store(
    catalog: &Catalog,
    store: Store,
    live: &std::collections::BTreeMap<String, Vec<LiveColumn>>,
) -> Vec<DiffItem> {
    let history_triggers = catalog
        .for_store(Store::Postgres)
        .into_iter()
        .filter(|entity| entity.generate.history)
        .map(|entity| format!("{}_history", entity.relation))
        .collect();
    diff_store_with_triggers(catalog, store, live, &history_triggers)
}

fn diff_store_with_triggers(
    catalog: &Catalog,
    store: Store,
    live: &std::collections::BTreeMap<String, Vec<LiveColumn>>,
    history_triggers: &std::collections::BTreeSet<String>,
) -> Vec<DiffItem> {
    let qualify = |rel: &str| format!("{}.{rel}", store.qualifier());
    let mut diffs = Vec::new();

    for entity in catalog.for_store(store) {
        let Some(live_cols) = live.get(&entity.relation) else {
            diffs.push(DiffItem {
                relation: qualify(&entity.relation),
                severity: Severity::Safe,
                message: format!("relation {} is absent; create table", entity.relation),
            });
            continue;
        };
        diff_entity(entity, store, live_cols, &qualify, &mut diffs);
    }

    if store == Store::Postgres {
        for entity in catalog.for_store(store) {
            if !entity.generate.history {
                continue;
            }
            let companion = format!("{}_history", entity.relation);
            match live.get(&companion) {
                None => diffs.push(DiffItem {
                    relation: qualify(&companion),
                    severity: Severity::Safe,
                    message: format!(
                        "history companion {companion} is absent; create companion + trigger"
                    ),
                }),
                Some(columns) => diff_history_companion(entity, columns, &qualify, &mut diffs),
            }
            if !history_triggers.contains(&companion) {
                diffs.push(DiffItem {
                    relation: qualify(&companion),
                    severity: Severity::Safe,
                    message: format!("history trigger for {companion} is absent or disabled"),
                });
            }
        }
    }
    diffs
}

/// Compare the full live Postgres shape, including history triggers.
#[must_use]
pub fn diff_postgres(catalog: &Catalog, live: &LivePostgres) -> Vec<DiffItem> {
    diff_store_with_triggers(
        catalog,
        Store::Postgres,
        &live.columns,
        &live.history_triggers,
    )
}

fn diff_history_companion(
    entity: &Entity,
    live_cols: &[LiveColumn],
    qualify: &impl Fn(&str) -> String,
    diffs: &mut Vec<DiffItem>,
) {
    let relation = format!("{}_history", entity.relation);
    let live_by_name: std::collections::BTreeMap<&str, &LiveColumn> = live_cols
        .iter()
        .map(|column| (column.name.as_str(), column))
        .collect();
    for expected in er_entity_gen::HISTORY_COMPANION_COLUMNS {
        let Some(live) = live_by_name.get(expected.name) else {
            diffs.push(DiffItem {
                relation: qualify(&relation),
                severity: Severity::Breaking,
                message: format!("history column {} is absent", expected.name),
            });
            continue;
        };
        if live.type_name != expected.type_name {
            diffs.push(DiffItem {
                relation: qualify(&relation),
                severity: Severity::Breaking,
                message: format!(
                    "history column {}: type {} -> {}",
                    expected.name, live.type_name, expected.type_name
                ),
            });
        }
        if live.nullable != expected.nullable {
            diffs.push(DiffItem {
                relation: qualify(&relation),
                severity: Severity::Breaking,
                message: format!(
                    "history column {}: nullable {} -> {}",
                    expected.name, live.nullable, expected.nullable
                ),
            });
        }
        let live_default = live.default.as_deref().map(normalize_default);
        let expected_default = expected.default.map(normalize_default);
        if expected.serial {
            if live.default.is_none() {
                diffs.push(DiffItem {
                    relation: qualify(&relation),
                    severity: Severity::Breaking,
                    message: format!(
                        "history column {}: sequence default is absent",
                        expected.name
                    ),
                });
            }
        } else if live_default != expected_default {
            let severity = if live_default.is_none() && expected_default.is_some() {
                Severity::Safe
            } else {
                Severity::Breaking
            };
            diffs.push(DiffItem {
                relation: qualify(&relation),
                severity,
                message: format!(
                    "history column {}: default {} -> {}",
                    expected.name,
                    default_text(live_default.as_deref()),
                    default_text(expected_default.as_deref())
                ),
            });
        }
    }

    let declared_order = er_entity_gen::HISTORY_COMPANION_COLUMNS
        .iter()
        .map(|column| column.name)
        .collect::<Vec<_>>();
    let live_order = live_cols
        .iter()
        .filter(|live| {
            er_entity_gen::HISTORY_COMPANION_COLUMNS
                .iter()
                .any(|expected| expected.name == live.name)
        })
        .map(|column| column.name.as_str())
        .collect::<Vec<_>>();
    if live_order != declared_order {
        diffs.push(DiffItem {
            relation: qualify(&relation),
            severity: Severity::Breaking,
            message: "column order differs from the declared history companion".to_string(),
        });
    }

    for live in live_cols {
        if er_entity_gen::HISTORY_COMPANION_COLUMNS
            .iter()
            .any(|expected| expected.name == live.name)
        {
            continue;
        }
        let (severity, message) = if live.nullable || live.has_default() {
            (
                Severity::Ahead,
                format!(
                    "history column {} is in the live store but not declared",
                    live.name
                ),
            )
        } else {
            (
                Severity::Breaking,
                format!(
                    "history column {} is in the live store but not declared and is NOT NULL without a default; DROP NOT NULL first",
                    live.name
                ),
            )
        };
        diffs.push(DiffItem {
            relation: qualify(&relation),
            severity,
            message,
        });
    }
}

/// May the reconciler add a column the live store is missing, on its own?
///
/// Nullable columns, always. A NOT NULL column only when the entity declares a
/// `default`: the planner backfills existing rows, and the old release's
/// column-named INSERTs (E011) receive the default for the new column. On
/// Postgres a non-volatile default is metadata-only since v11; DuckLake uses
/// separate ADD, backfill, SET DEFAULT and SET NOT NULL operations because it
/// rejects constraints in ADD COLUMN.
///
/// The deploy gate (`er-server migrate --expect-additive`) plans against the
/// live store BEFORE any fixup runs, so a NOT NULL column this rule reads as
/// breaking can never reach the fixup that would heal it — measured on the
/// #805 deploy, whose `tags.kind text NOT NULL DEFAULT 'user'` refused the
/// schema-migrate hook until this rule learned what a default means (#904).
pub(crate) fn missing_column_is_additive(_store: Store, col: &Column) -> bool {
    col.nullable || col.default.is_some()
}

fn diff_entity(
    entity: &Entity,
    store: Store,
    live_cols: &[LiveColumn],
    qualify: &impl Fn(&str) -> String,
    diffs: &mut Vec<DiffItem>,
) {
    let live_by_name: std::collections::BTreeMap<&str, &LiveColumn> =
        live_cols.iter().map(|c| (c.name.as_str(), c)).collect();

    for col in &entity.columns {
        let Some(live) = live_by_name.get(col.name.as_str()) else {
            // A declared column missing from the live store: adding a nullable
            // column is safe; a NOT NULL add needs a default.
            let severity = if missing_column_is_additive(store, col) {
                Severity::Safe
            } else {
                Severity::Breaking
            };
            diffs.push(DiffItem {
                relation: qualify(&entity.relation),
                severity,
                message: format!("column {} is absent; add column", col.name),
            });
            continue;
        };
        let expected_type = match store {
            Store::Postgres => expected_pg_type(col),
            Store::Duckdb => col.col_type.ducklake_type(),
        };
        if live.type_name != expected_type {
            diffs.push(DiffItem {
                relation: qualify(&entity.relation),
                severity: Severity::Breaking,
                message: format!(
                    "column {}: type {} -> {}",
                    col.name, live.type_name, expected_type
                ),
            });
        }
        // The live store allowing NULL where the entity declares NOT NULL is a
        // loosened constraint (breaking); the reverse is a tightening the differ
        // does not force here.
        if live.nullable && !col.nullable {
            diffs.push(DiffItem {
                relation: qualify(&entity.relation),
                severity: Severity::Breaking,
                message: format!("column {}: nullable -> NOT NULL", col.name),
            });
        }
        let live_default = live.default.as_deref().map(normalize_default);
        let expected_default = col.default.as_deref().map(normalize_default);
        if col.serial {
            if live.default.is_none() {
                diffs.push(DiffItem {
                    relation: qualify(&entity.relation),
                    severity: Severity::Breaking,
                    message: format!("column {}: sequence default is absent", col.name),
                });
            }
        } else if live_default != expected_default {
            let severity = if live_default.is_none() && expected_default.is_some() {
                Severity::Safe
            } else {
                Severity::Breaking
            };
            diffs.push(DiffItem {
                relation: qualify(&entity.relation),
                severity,
                message: format!(
                    "column {}: default {} -> {}",
                    col.name,
                    default_text(live_default.as_deref()),
                    default_text(expected_default.as_deref())
                ),
            });
        }
    }

    let declared_order = entity
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect::<Vec<_>>();
    let shared_order = live_cols
        .iter()
        .filter(|live| entity.columns.iter().any(|column| column.name == live.name))
        .map(|live| live.name.as_str());
    let missing_order = entity
        .columns
        .iter()
        .filter(|column| !live_by_name.contains_key(column.name.as_str()))
        .map(|column| column.name.as_str());
    let final_order = shared_order.chain(missing_order).collect::<Vec<_>>();
    let has_undeclared = live_cols
        .iter()
        .any(|live| !entity.columns.iter().any(|column| column.name == live.name));
    let order_differs = final_order != declared_order || (entity.generate.append && has_undeclared);
    if order_differs {
        let severity = if entity.generate.append {
            Severity::Breaking
        } else {
            Severity::Ahead
        };
        diffs.push(DiffItem {
            relation: qualify(&entity.relation),
            severity,
            message: format!(
                "column order differs from the declared positional contract: {final_order:?} -> {declared_order:?}"
            ),
        });
    }

    // Columns in the live store the entity does not declare are ahead only
    // when this catalog's INSERTs can still satisfy them. E011 makes their
    // extra read shape harmless, but a required value the old code cannot
    // supply makes a rollback unsafe until an operator drops NOT NULL.
    let declared: std::collections::BTreeSet<&str> =
        entity.columns.iter().map(|c| c.name.as_str()).collect();
    for live in live_cols {
        if declared.contains(live.name.as_str()) {
            continue;
        }
        let (severity, message) = if live.nullable || live.has_default() {
            (
                Severity::Ahead,
                format!("column {} is in the live store but not declared", live.name),
            )
        } else {
            (
                Severity::Breaking,
                format!(
                    "column {} is in the live store but not declared and is NOT NULL without a default; DROP NOT NULL first",
                    live.name
                ),
            )
        };
        diffs.push(DiffItem {
            relation: qualify(&entity.relation),
            severity,
            message,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const JOB_YAML: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../entities/job/entity.yaml"
    ));

    fn catalog() -> Catalog {
        Catalog::from_entities(vec![serde_norway::from_str(JOB_YAML).unwrap()]).unwrap()
    }

    fn live_job() -> Vec<LiveColumn> {
        // The live `jobs` row as the current ensure_schema creates it (job columns
        // widened to bigint already).
        let entity: Entity = serde_norway::from_str(JOB_YAML).unwrap();
        [
            ("id", "text", false),
            ("org_id", "text", false),
            ("dataset_id", "text", true),
            ("kind", "text", false),
            ("params", "jsonb", false),
            ("state", "text", false),
            ("priority", "bigint", false),
            ("idempotency_key", "text", true),
            ("run_id", "text", true),
            ("attempt", "bigint", false),
            ("max_attempts", "bigint", false),
            ("error_class", "text", true),
            ("error_detail", "text", true),
            ("not_before", "timestamptz", true),
            ("created_by", "text", true),
            ("schedule_id", "text", true),
            ("resource_class", "text", true),
            ("trace_context", "text", true),
            ("structural_fingerprint", "text", true),
            ("policy_hash", "text", true),
            ("image_digest", "text", true),
            ("clear_number", "bigint", true),
            ("owner_epoch", "text", true),
            ("created_at", "timestamptz", false),
            ("updated_at", "timestamptz", false),
            ("started_at", "timestamptz", true),
            ("finished_at", "timestamptz", true),
        ]
        .into_iter()
        .map(|(n, t, nl)| {
            let declared = entity
                .columns
                .iter()
                .find(|column| column.name == n)
                .unwrap();
            LiveColumn {
                name: n.to_string(),
                type_name: t.to_string(),
                nullable: nl,
                default: declared.default.clone(),
            }
        })
        .collect()
    }

    fn live_history() -> Vec<LiveColumn> {
        [
            (
                "history_id",
                "bigint",
                false,
                Some("nextval('history_seq')"),
            ),
            ("row_id", "text", false, None),
            ("op", "text", false, None),
            ("changed_at", "timestamptz", false, Some("now()")),
            ("actor", "text", false, None),
            ("old_row", "jsonb", true, None),
            ("new_row", "jsonb", true, None),
        ]
        .into_iter()
        .map(|(name, type_name, nullable, default)| LiveColumn {
            name: name.to_string(),
            type_name: type_name.to_string(),
            nullable,
            default: default.map(str::to_string),
        })
        .collect()
    }

    fn webhook_catalog() -> Catalog {
        Catalog::from_entities(vec![
            serde_norway::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../entities/webhook/entity.yaml"
            )))
            .unwrap(),
        ])
        .unwrap()
    }

    fn live_webhooks(with_trigger: bool) -> LivePostgres {
        let entity = webhook_catalog().by_name("webhook").unwrap().clone();
        let columns = entity
            .columns
            .iter()
            .map(|column| LiveColumn {
                name: column.name.clone(),
                type_name: column.col_type.postgres_type().to_string(),
                nullable: column.nullable,
                default: column.default.clone(),
            })
            .collect();
        LivePostgres {
            columns: BTreeMap::from([
                ("webhooks".to_string(), columns),
                ("webhooks_history".to_string(), live_history()),
            ]),
            history_triggers: if with_trigger {
                std::collections::BTreeSet::from(["webhooks_history".to_string()])
            } else {
                std::collections::BTreeSet::default()
            },
            indexes: std::collections::BTreeMap::new(),
            constraints: std::collections::BTreeSet::new(),
        }
    }

    #[test]
    fn a_matching_schema_has_no_diff() {
        let mut live = BTreeMap::new();
        live.insert("jobs".to_string(), live_job());
        assert_eq!(diff_store(&catalog(), Store::Postgres, &live), Vec::new());
    }

    #[test]
    fn reordered_columns_are_ahead_when_statements_name_columns() {
        let mut cols = live_job();
        cols.swap(0, 1);
        let live = BTreeMap::from([("jobs".to_string(), cols)]);

        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        assert!(plan.is_empty(), "{plan:?}");
        assert!(plan.breaking.is_empty(), "{:?}", plan.breaking);
        assert!(
            plan.ahead
                .iter()
                .any(|diff| diff.message.contains("column order")),
            "{:?}",
            plan.ahead
        );
    }

    #[test]
    fn a_positional_append_rejects_an_extra_column() {
        let entity: Entity = serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/raw_record/entity.yaml"
        )))
        .unwrap();
        let mut columns = entity
            .columns
            .iter()
            .map(|column| LiveColumn {
                name: column.name.clone(),
                type_name: column.col_type.ducklake_type().to_string(),
                nullable: column.nullable,
                default: column.default.clone(),
            })
            .collect::<Vec<_>>();
        columns.push(LiveColumn {
            name: "future_note".to_string(),
            type_name: "VARCHAR".to_string(),
            nullable: true,
            default: None,
        });
        let catalog = Catalog::from_entities(vec![entity]).unwrap();
        let live = BTreeMap::from([("raw_records".to_string(), columns)]);

        let plan = plan_migration(&catalog, Store::Duckdb, &live);
        assert!(
            plan.breaking
                .iter()
                .any(|diff| diff.message.contains("column order")),
            "{:?}",
            plan.breaking
        );
    }

    #[test]
    fn an_added_column_may_land_mid_order_when_statements_name_columns() {
        let cols = live_job()
            .into_iter()
            .filter(|column| column.name != "run_id")
            .collect();
        let live = BTreeMap::from([("jobs".to_string(), cols)]);

        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        assert!(plan.breaking.is_empty(), "{:?}", plan.breaking);
        assert!(
            plan.statements
                .iter()
                .any(|statement| statement.sql.contains("ADD COLUMN run_id")),
            "{plan:?}"
        );
    }

    #[test]
    fn equivalent_default_casts_are_not_a_diff() {
        let mut cols = live_job();
        cols.iter_mut()
            .find(|column| column.name == "state")
            .unwrap()
            .default = Some("'queued'::text".to_string());
        let live = BTreeMap::from([("jobs".to_string(), cols)]);

        assert_eq!(diff_store(&catalog(), Store::Postgres, &live), Vec::new());
    }

    #[test]
    fn a_missing_default_is_added_and_ledgers_set_default() {
        let mut cols = live_job();
        cols.iter_mut()
            .find(|column| column.name == "state")
            .unwrap()
            .default = None;
        let live = BTreeMap::from([("jobs".to_string(), cols)]);

        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        assert!(plan.breaking.is_empty(), "{:?}", plan.breaking);
        assert_eq!(plan.statements.len(), 1, "{plan:?}");
        assert!(
            plan.statements[0]
                .sql
                .contains("ALTER COLUMN state SET DEFAULT 'queued'"),
            "{:?}",
            plan.statements
        );
    }

    #[test]
    fn changed_and_removed_defaults_are_breaking() {
        let mut cols = live_job();
        cols.iter_mut()
            .find(|column| column.name == "state")
            .unwrap()
            .default = Some("'running'".to_string());
        let live = BTreeMap::from([("jobs".to_string(), cols)]);
        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        assert!(
            plan.breaking
                .iter()
                .any(|diff| diff.message.contains("default") && diff.message.contains("state")),
            "{:?}",
            plan.breaking
        );

        let mut entity: Entity = serde_norway::from_str(JOB_YAML).unwrap();
        entity
            .columns
            .iter_mut()
            .find(|column| column.name == "state")
            .unwrap()
            .default = None;
        let without_default = Catalog::from_entities(vec![entity]).unwrap();
        let plan = plan_migration(&without_default, Store::Postgres, &live);
        assert!(
            plan.breaking
                .iter()
                .any(|diff| diff.message.contains("default") && diff.message.contains("state")),
            "{:?}",
            plan.breaking
        );
    }

    #[test]
    fn an_integer_column_is_a_breaking_type_diff() {
        let mut cols = live_job();
        cols.iter_mut()
            .find(|c| c.name == "priority")
            .unwrap()
            .type_name = "integer".to_string();
        let mut live = BTreeMap::new();
        live.insert("jobs".to_string(), cols);
        let diffs = diff_store(&catalog(), Store::Postgres, &live);
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].severity, Severity::Breaking);
        assert!(
            diffs[0]
                .message
                .contains("priority: type integer -> bigint")
        );
    }

    #[test]
    fn an_undeclared_live_column_means_the_store_is_ahead_not_broken() {
        let mut cols = live_job();
        cols.push(LiveColumn {
            name: "legacy_note".to_string(),
            type_name: "text".to_string(),
            nullable: true,
            default: None,
        });
        let mut live = BTreeMap::new();
        live.insert("jobs".to_string(), cols);
        let diffs = diff_store(&catalog(), Store::Postgres, &live);
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].severity, Severity::Ahead);
        // A plan tolerates it: nothing to apply, nothing refused, reported.
        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        assert!(plan.is_empty(), "{plan:?}");
        assert_eq!(plan.ahead.len(), 1);
    }

    #[test]
    fn an_ahead_not_null_column_without_a_default_is_breaking() {
        let mut cols = live_job();
        cols.push(LiveColumn {
            name: "required_by_newer_release".to_string(),
            type_name: "text".to_string(),
            nullable: false,
            default: None,
        });
        let mut live = BTreeMap::new();
        live.insert("jobs".to_string(), cols);

        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        assert!(plan.statements.is_empty(), "{plan:?}");
        assert!(plan.ahead.is_empty(), "{:?}", plan.ahead);
        assert_eq!(plan.breaking.len(), 1, "{:?}", plan.breaking);
        assert!(
            plan.breaking[0].message.contains("DROP NOT NULL"),
            "{:?}",
            plan.breaking[0]
        );
    }

    #[test]
    fn an_ahead_not_null_column_with_a_default_is_tolerated() {
        let mut cols = live_job();
        cols.push(LiveColumn {
            name: "required_by_newer_release".to_string(),
            type_name: "text".to_string(),
            nullable: false,
            default: Some("'filled'".to_string()),
        });
        let mut live = BTreeMap::new();
        live.insert("jobs".to_string(), cols);

        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        assert!(plan.is_empty(), "{plan:?}");
        assert!(plan.breaking.is_empty(), "{:?}", plan.breaking);
        assert_eq!(plan.ahead.len(), 1, "{:?}", plan.ahead);
    }

    #[test]
    fn the_catalog_hash_is_stable_and_moves_with_the_ddl() {
        let a = catalog_hash(&catalog(), Store::Postgres);
        let b = catalog_hash(&catalog(), Store::Postgres);
        assert_eq!(a, b);
        assert_eq!(a.len(), 64, "sha256 hex");
        // A different catalog (one more nullable column) is a different version.
        let mut entity: Entity = serde_norway::from_str(JOB_YAML).unwrap();
        entity.columns.push(er_entity_spec::Column {
            name: "extra".to_string(),
            ..entity.columns.last().unwrap().clone()
        });
        let changed = Catalog::from_entities(vec![entity]).unwrap();
        assert_ne!(a, catalog_hash(&changed, Store::Postgres));
        // The lake version of a Postgres-only catalog hashes nothing, and is
        // still a deterministic value.
        assert_eq!(
            catalog_hash(&catalog(), Store::Duckdb),
            catalog_hash(&catalog(), Store::Duckdb)
        );
    }

    #[test]
    fn the_lake_reconciler_leaves_stage_relations_alone() {
        let full = er_entities::catalog::catalog();
        let owned = lake_relations(&full);
        let stage = er_schema::model::stage_owned();
        for s in &stage {
            assert!(!owned.contains(s), "{s} is stage-materialised");
        }
        assert!(owned.contains(&"raw_records".to_string()));
        assert!(owned.contains(&"schema_migrations".to_string()));
        // And the narrowed catalog has exactly those relations.
        let skip: std::collections::BTreeSet<String> = stage.into_iter().collect();
        let narrowed = catalog_without(&full, Store::Duckdb, &skip).unwrap();
        let mut names: Vec<String> = narrowed
            .for_store(Store::Duckdb)
            .into_iter()
            .map(|e| e.relation.clone())
            .collect();
        names.sort();
        let mut expected = owned;
        expected.sort();
        assert_eq!(names, expected);
    }

    #[test]
    fn an_absent_history_companion_is_a_safe_diff() {
        let webhook: Entity = serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/webhook/entity.yaml"
        )))
        .unwrap();
        let live_cols: Vec<LiveColumn> = webhook
            .columns
            .iter()
            .map(|c| LiveColumn {
                name: c.name.clone(),
                type_name: c.col_type.postgres_type().to_string(),
                nullable: c.nullable,
                default: if c.serial {
                    Some("nextval('generated_sequence')".to_string())
                } else {
                    c.default.clone()
                },
            })
            .collect();
        let catalog = Catalog::from_entities(vec![webhook]).unwrap();
        let mut live = BTreeMap::new();
        live.insert("webhooks".to_string(), live_cols);

        let diffs = diff_store(&catalog, Store::Postgres, &live);
        assert_eq!(diffs.len(), 1, "{diffs:?}");
        assert_eq!(diffs[0].severity, Severity::Safe);
        assert!(diffs[0].message.contains("webhooks_history is absent"));

        live.insert("webhooks_history".to_string(), live_history());
        assert_eq!(diff_store(&catalog, Store::Postgres, &live), Vec::new());
    }

    #[test]
    fn a_malformed_history_companion_is_breaking() {
        let mut live = live_webhooks(true);
        live.columns
            .get_mut("webhooks_history")
            .unwrap()
            .retain(|column| column.name != "actor");

        let plan = plan_postgres_migration(&webhook_catalog(), &live);
        assert!(plan.statements.is_empty(), "{plan:?}");
        assert!(
            plan.breaking
                .iter()
                .any(|diff| diff.relation == "public.webhooks_history"
                    && diff.message.contains("actor")),
            "{:?}",
            plan.breaking
        );
    }

    #[test]
    fn a_history_default_change_is_breaking() {
        let mut live = live_webhooks(true);
        live.columns
            .get_mut("webhooks_history")
            .unwrap()
            .iter_mut()
            .find(|column| column.name == "changed_at")
            .unwrap()
            .default = Some("'1970-01-01'::timestamptz".to_string());

        let plan = plan_postgres_migration(&webhook_catalog(), &live);
        assert!(plan.statements.is_empty(), "{plan:?}");
        assert!(
            plan.breaking
                .iter()
                .any(|diff| diff.message.contains("changed_at")
                    && diff.message.contains("default")),
            "{:?}",
            plan.breaking
        );
    }

    #[test]
    fn a_history_column_order_change_is_breaking() {
        let mut live = live_webhooks(true);
        live.columns.get_mut("webhooks_history").unwrap().swap(0, 1);

        let plan = plan_postgres_migration(&webhook_catalog(), &live);
        assert!(plan.statements.is_empty(), "{plan:?}");
        assert!(
            plan.breaking
                .iter()
                .any(|diff| diff.message.contains("column order")),
            "{:?}",
            plan.breaking
        );
    }

    #[test]
    fn a_missing_history_default_is_added() {
        let mut live = live_webhooks(true);
        live.columns
            .get_mut("webhooks_history")
            .unwrap()
            .iter_mut()
            .find(|column| column.name == "changed_at")
            .unwrap()
            .default = None;

        let plan = plan_postgres_migration(&webhook_catalog(), &live);
        assert!(plan.breaking.is_empty(), "{:?}", plan.breaking);
        assert!(
            plan.statements.iter().any(|statement| statement
                .sql
                .contains("ALTER COLUMN changed_at SET DEFAULT now()")),
            "{plan:?}"
        );
    }

    #[test]
    fn a_missing_history_trigger_is_recreated() {
        let live = live_webhooks(false);
        let plan = plan_postgres_migration(&webhook_catalog(), &live);

        assert!(plan.breaking.is_empty(), "{:?}", plan.breaking);
        assert!(
            plan.statements.iter().any(|statement| statement
                .sql
                .contains("CREATE OR REPLACE TRIGGER er_history_webhooks")),
            "{plan:?}"
        );
    }

    #[test]
    fn a_missing_relation_is_a_safe_create() {
        let diffs = diff_store(&catalog(), Store::Postgres, &BTreeMap::new());
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].severity, Severity::Safe);
        assert!(diffs[0].message.contains("create table"));
    }

    /// The #904 deploy: `tags.kind` is NOT NULL **with a default**, so a store
    /// that predates it must read as additive — the schema-migrate hook plans
    /// before any fixup runs, and reading it breaking made the release
    /// undeployable.
    #[test]
    fn a_not_null_column_with_a_default_is_a_safe_add_on_postgres() {
        const TAG_YAML: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/tag/entity.yaml"
        ));
        let mut tag: Entity = serde_norway::from_str(TAG_YAML).unwrap();
        let added = tag
            .columns
            .iter()
            .filter(|column| column.name == "kind" || column.name == "apply_min_role")
            .cloned()
            .collect::<Vec<_>>();
        tag.columns
            .retain(|column| column.name != "kind" && column.name != "apply_min_role");
        tag.columns.extend(added);
        // The live store as a pre-#805 deploy left it: every column but the
        // two the release added, modeled at the end for the positional contract.
        let live_cols: Vec<LiveColumn> = tag
            .columns
            .iter()
            .filter(|c| c.name != "kind" && c.name != "apply_min_role")
            .map(|c| LiveColumn {
                name: c.name.clone(),
                type_name: c.col_type.postgres_type().to_string(),
                nullable: c.nullable,
                default: if c.serial {
                    Some("nextval('generated_sequence')".to_string())
                } else {
                    c.default.clone()
                },
            })
            .collect();
        let catalog = Catalog::from_entities(vec![tag]).unwrap();
        let mut live = BTreeMap::new();
        live.insert("tags".to_string(), live_cols);
        live.insert("tags_history".to_string(), live_history());

        let diffs = diff_store(&catalog, Store::Postgres, &live);
        assert_eq!(diffs.len(), 2, "{diffs:?}");
        assert!(
            diffs.iter().all(|d| d.severity == Severity::Safe),
            "both additions must read additive: {diffs:?}"
        );
        assert!(diffs.iter().any(|d| d.message.contains("kind is absent")));
    }

    #[test]
    fn default_normalization_removes_only_top_level_casts_and_parentheses() {
        assert_eq!(normalize_default("'queued'::text"), "'queued'");
        assert_eq!(normalize_default("(('{}'::jsonb))"), "'{}'");
        assert_eq!(normalize_default("'a::b'::text"), "'a::b'");
        assert_eq!(normalize_default("now()"), "now()");
        assert_eq!(
            normalize_default("nextval('history_seq')"),
            "nextval('history_seq')"
        );
    }

    #[test]
    fn missing_column_additivity() {
        let col = |nullable: bool, default: Option<&str>| Column {
            name: "c".to_string(),
            col_type: er_entity_spec::ColumnType::Varchar,
            nullable,
            description: "a probe column".to_string(),
            visibility: er_entity_spec::Visibility::Public,
            volatile: false,
            default: default.map(str::to_string),
            serial: false,
            references: None,
            accepted_values: None,
        };
        // Nullable is additive on both stores.
        assert!(missing_column_is_additive(
            Store::Postgres,
            &col(true, None)
        ));
        assert!(missing_column_is_additive(Store::Duckdb, &col(true, None)));
        // NOT NULL with a default is additive on both stores.
        assert!(missing_column_is_additive(
            Store::Postgres,
            &col(false, Some("'user'"))
        ));
        assert!(missing_column_is_additive(
            Store::Duckdb,
            &col(false, Some("'user'"))
        ));
        // NOT NULL without a default stays breaking everywhere.
        assert!(!missing_column_is_additive(
            Store::Postgres,
            &col(false, None)
        ));
        assert!(!missing_column_is_additive(
            Store::Duckdb,
            &col(false, None)
        ));
    }
}
