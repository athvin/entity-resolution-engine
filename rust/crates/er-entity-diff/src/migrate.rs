//! The migration-plan writer. A safe difference (a new table, or a new column
//! whose required values have defaults) becomes a statement the plan applies; a
//! breaking one (a drop, a retype, a loosened key) is refused — the operator
//! writes that migration by hand and the differ verifies the result. `migrate
//! plan` auto-generates safe operations only.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use er_entity_spec::{Catalog, Column, Entity, Store};

use crate::{DiffItem, LiveColumn, LivePostgres, Severity, diff_store_with_triggers};

/// One statement a plan applies, with the relation it touches (what the
/// `schema_migrations` ledger records beside the SQL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// The store-qualified relation (`public.jobs`, `lake.main.raw_records`).
    pub relation: String,
    /// The DDL statement, as applied.
    pub sql: String,
}

impl std::fmt::Display for Planned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.sql)
    }
}

/// The deployment phase in which a mutation is legal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MutationPhase {
    BeforeReconcile,
    Reconcile,
    AfterReconcile,
    OnlineIndexes,
    Contract,
}

impl MutationPhase {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BeforeReconcile => "before-reconcile",
            Self::Reconcile => "reconcile",
            Self::AfterReconcile => "after-reconcile",
            Self::OnlineIndexes => "online-indexes",
            Self::Contract => "post-retire-contract",
        }
    }
}

/// The kind of schema footprint a mutation covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutationKind {
    Column,
    Constraint,
    Index,
    Companion,
    Fixup,
    Validation,
}

impl MutationKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Column => "column",
            Self::Constraint => "constraint",
            Self::Index => "index",
            Self::Companion => "companion",
            Self::Fixup => "fixup",
            Self::Validation => "validation",
        }
    }
}

/// One ordered schema mutation, including work outside the catalog column diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutation {
    pub phase: MutationPhase,
    pub kind: MutationKind,
    pub relation: String,
    pub sql: String,
    pub additive: bool,
}

/// A migration plan for one store.
#[derive(Debug, Clone, Default)]
pub struct MigrationPlan {
    /// Statements that reconcile the live store to the catalog, in order.
    pub statements: Vec<Planned>,
    /// Differences that cannot be auto-applied; each needs a hand-written migration.
    pub breaking: Vec<DiffItem>,
    /// Columns the live store carries beyond the catalog: tolerated, reported,
    /// never dropped (see [`Severity::Ahead`]).
    pub ahead: Vec<DiffItem>,
    /// Ordered catalog, constraint, index, companion and named-fixup mutations.
    pub mutations: Vec<Mutation>,
}

impl MigrationPlan {
    /// Whether the plan has nothing to do and nothing it refuses (an ahead store
    /// is still "nothing to do").
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.statements.is_empty() && self.breaking.is_empty() && self.mutations.is_empty()
    }
}

/// Order entities so a referenced relation precedes the relation that references
/// it (a depth-first topological order over column `references`), so CREATE TABLE
/// statements apply without a dangling foreign key. Cycles (none in practice) fall
/// back to first-visit order.
fn topo_order<'a>(entities: &[&'a Entity]) -> Vec<&'a Entity> {
    let by_rel: BTreeMap<&str, &'a Entity> =
        entities.iter().map(|e| (e.relation.as_str(), *e)).collect();
    let mut visited = std::collections::BTreeSet::new();
    let mut ordered = Vec::new();

    fn visit<'a>(
        entity: &'a Entity,
        by_rel: &BTreeMap<&str, &'a Entity>,
        visited: &mut std::collections::BTreeSet<String>,
        ordered: &mut Vec<&'a Entity>,
    ) {
        if !visited.insert(entity.relation.clone()) {
            return;
        }
        for col in &entity.columns {
            if let Some(reference) = &col.references
                && let Some(dep) = by_rel.get(reference.relation.as_str())
            {
                visit(dep, by_rel, visited, ordered);
            }
        }
        ordered.push(entity);
    }

    for entity in entities {
        visit(entity, &by_rel, &mut visited, &mut ordered);
    }
    ordered
}

/// An addable column's migration for the given store — nullable columns always
/// qualify, a NOT NULL column only with a declared default (see
/// `missing_column_is_additive`). The plan must carry both clauses: without
/// `NOT NULL` the store drifts from the catalog, without `DEFAULT` the old
/// release's column-named INSERTs (E011) start failing underneath the deploy.
/// DuckLake takes separate steps because it rejects constraints in ADD COLUMN.
fn add_column_sql(store: Store, relation: &str, column: &Column) -> String {
    match store {
        Store::Duckdb => {
            let mut sql = format!(
                "ALTER TABLE lake.main.{relation} ADD COLUMN {} {};",
                column.name,
                column.col_type.ducklake_type()
            );
            if let Some(default) = &column.default {
                let _ = write!(
                    sql,
                    " UPDATE lake.main.{relation} SET {} = {default} WHERE {} IS NULL; \
                     ALTER TABLE lake.main.{relation} ALTER COLUMN {} SET DEFAULT {default};",
                    column.name, column.name, column.name
                );
            }
            if !column.nullable {
                let _ = write!(
                    sql,
                    " ALTER TABLE lake.main.{relation} ALTER COLUMN {} SET NOT NULL;",
                    column.name
                );
            }
            sql
        }
        Store::Postgres => {
            let mut sql = format!(
                "ALTER TABLE public.{relation} ADD COLUMN {} {}",
                column.name,
                column.col_type.postgres_type()
            );
            if !column.nullable {
                sql.push_str(" NOT NULL");
            }
            if let Some(default) = &column.default {
                sql.push_str(" DEFAULT ");
                sql.push_str(default);
            }
            // Born with the constraints the fresh DDL gives the column (#914),
            // so a store healed by this ADD enforces what a fresh one does.
            if let Some(reference) = &column.references {
                let _ = write!(
                    sql,
                    " REFERENCES {}({})",
                    reference.relation, reference.column
                );
            }
            if let Some(values) = &column.accepted_values {
                let set = values
                    .iter()
                    .map(|v| format!("'{}'", v.replace('\'', "''")))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = write!(sql, " CHECK ({} IN ({set}))", column.name);
            }
            sql.push(';');
            sql
        }
    }
}

/// The `CREATE TABLE` statement for an entity in the given store.
fn create_table_sql(store: Store, entity: &Entity) -> String {
    match store {
        Store::Duckdb => er_entity_gen::emit_lake_ddl(entity)
            .map(|s| format!("{s};"))
            .unwrap_or_default(),
        Store::Postgres => er_entity_gen::emit_postgres_ddl(entity).unwrap_or_default(),
    }
}

/// Build a migration plan: the safe statements that reconcile the live store to
/// the catalog, plus the breaking differences it refuses to auto-apply.
#[must_use]
pub fn plan_migration(
    catalog: &Catalog,
    store: Store,
    live: &BTreeMap<String, Vec<LiveColumn>>,
) -> MigrationPlan {
    let history_triggers = catalog
        .for_store(Store::Postgres)
        .into_iter()
        .filter(|entity| entity.generate.history)
        .map(|entity| format!("{}_history", entity.relation))
        .collect();
    plan_migration_with_triggers(catalog, store, live, &history_triggers)
}

fn plan_migration_with_triggers(
    catalog: &Catalog,
    store: Store,
    live: &BTreeMap<String, Vec<LiveColumn>>,
    history_triggers: &std::collections::BTreeSet<String>,
) -> MigrationPlan {
    // Breaking and ahead differences come straight from the differ.
    let (breaking, ahead): (Vec<DiffItem>, Vec<DiffItem>) =
        diff_store_with_triggers(catalog, store, live, history_triggers)
            .into_iter()
            .filter(|d| d.severity != Severity::Safe)
            .partition(|d| d.severity == Severity::Breaking);
    let mut plan = MigrationPlan {
        statements: Vec::new(),
        breaking,
        ahead,
        mutations: Vec::new(),
    };

    // Safe operations are re-derived from the catalog so each statement is real
    // DDL (not a diff message): a missing relation -> CREATE TABLE; a missing
    // nullable column -> ADD COLUMN. CREATEs are ordered so a referenced table is
    // created before the table that references it (the FK is valid on apply).
    let qualify = |relation: &str| format!("{}.{relation}", store.qualifier());
    let mut needs_history_prelude = false;
    for entity in topo_order(&catalog.for_store(store)) {
        match live.get(&entity.relation) {
            None => {
                // A fresh entity's Postgres DDL includes its history companion
                // and trigger, which call public.er_history() — the prelude
                // must precede it.
                needs_history_prelude |= store == Store::Postgres && entity.generate.history;
                plan.statements.push(Planned {
                    relation: qualify(&entity.relation),
                    sql: create_table_sql(store, entity),
                });
            }
            Some(cols) => {
                let present: std::collections::BTreeSet<&str> =
                    cols.iter().map(|c| c.name.as_str()).collect();
                for column in &entity.columns {
                    if !present.contains(column.name.as_str())
                        && crate::missing_column_is_additive(store, column)
                    {
                        plan.statements.push(Planned {
                            relation: qualify(&entity.relation),
                            sql: add_column_sql(store, &entity.relation, column),
                        });
                    }
                }
                for column in &entity.columns {
                    let live_column = cols.iter().find(|live| live.name == column.name);
                    if let Some(live_column) = live_column
                        && live_column.default.is_none()
                        && let Some(default) = &column.default
                    {
                        plan.statements.push(Planned {
                            relation: qualify(&entity.relation),
                            sql: format!(
                                "ALTER TABLE {} ALTER COLUMN {} SET DEFAULT {default};",
                                qualify(&entity.relation),
                                column.name
                            ),
                        });
                    }
                }
                let companion_relation = format!("{}_history", entity.relation);
                if store == Store::Postgres && entity.generate.history {
                    if let Some(columns) = live.get(&companion_relation) {
                        for expected in er_entity_gen::HISTORY_COMPANION_COLUMNS {
                            let live_column = columns
                                .iter()
                                .find(|live_column| live_column.name == expected.name);
                            if let Some(live_column) = live_column
                                && live_column.default.is_none()
                                && let Some(default) = expected.default
                            {
                                plan.statements.push(Planned {
                                    relation: qualify(&companion_relation),
                                    sql: format!(
                                        "ALTER TABLE {} ALTER COLUMN {} SET DEFAULT {default};",
                                        qualify(&companion_relation),
                                        expected.name
                                    ),
                                });
                            }
                        }
                    }
                    if (!live.contains_key(&companion_relation)
                        || !history_triggers.contains(&companion_relation))
                        && let Some(companion) = er_entity_gen::emit_history_companion_ddl(entity)
                    {
                        needs_history_prelude = true;
                        plan.statements.push(Planned {
                            relation: qualify(&companion_relation),
                            sql: companion,
                        });
                    }
                }
            }
        }
    }
    // The er_history() function every companion trigger calls, once, first
    // (CREATE OR REPLACE — idempotent against an already-provisioned database).
    if needs_history_prelude {
        plan.statements.insert(
            0,
            Planned {
                relation: "public.er_history()".to_string(),
                sql: er_entity_gen::history_prelude().to_string(),
            },
        );
    }
    plan
}

/// Build a migration plan from the full live Postgres shape.
#[must_use]
pub fn plan_postgres_migration(catalog: &Catalog, live: &LivePostgres) -> MigrationPlan {
    plan_migration_with_triggers(
        catalog,
        Store::Postgres,
        &live.columns,
        &live.history_triggers,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOB_YAML: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../entities/job/entity.yaml"
    ));

    fn catalog() -> Catalog {
        Catalog::from_entities(vec![serde_norway::from_str(JOB_YAML).unwrap()]).unwrap()
    }

    #[test]
    fn an_absent_relation_plans_a_create_table() {
        let plan = plan_migration(&catalog(), Store::Postgres, &BTreeMap::new());
        assert_eq!(plan.statements.len(), 1);
        assert!(
            plan.statements[0]
                .sql
                .contains("CREATE TABLE IF NOT EXISTS public.jobs")
        );
        assert_eq!(plan.breaking, Vec::new());
    }

    #[test]
    fn a_missing_nullable_column_plans_an_add_column_and_a_type_change_is_refused() {
        // Live `jobs` missing the nullable `run_id`, and with `priority` as integer.
        let cols: Vec<LiveColumn> = [
            ("id", "text", false),
            ("org_id", "text", false),
            ("kind", "text", false),
            ("params", "jsonb", false),
            ("state", "text", false),
            ("priority", "integer", false),
            ("idempotency_key", "text", true),
            ("attempt", "bigint", false),
            ("max_attempts", "bigint", false),
            ("not_before", "timestamptz", true),
            ("created_by", "text", true),
            ("schedule_id", "text", true),
            ("resource_class", "text", true),
            ("trace_context", "text", true),
            ("created_at", "timestamptz", false),
            ("updated_at", "timestamptz", false),
            ("started_at", "timestamptz", true),
            ("finished_at", "timestamptz", true),
        ]
        .into_iter()
        .map(|(n, t, nl)| LiveColumn {
            name: n.to_string(),
            type_name: t.to_string(),
            nullable: nl,
            default: None,
        })
        .collect();
        let mut live = BTreeMap::new();
        live.insert("jobs".to_string(), cols);

        let plan = plan_migration(&catalog(), Store::Postgres, &live);
        // run_id is a missing nullable column -> a safe ADD COLUMN.
        assert!(
            plan.statements
                .iter()
                .any(|s| s.sql.contains("ADD COLUMN run_id text")),
            "{:?}",
            plan.statements
        );
        // priority integer -> bigint is breaking and refused.
        assert!(
            plan.breaking
                .iter()
                .any(|d| d.message.contains("priority: type integer -> bigint"))
        );
    }

    /// The #904 deploy shape: a store from before `tags.kind` existed must
    /// plan additive — both new columns as statements, nothing breaking — and
    /// the NOT NULL one must carry its DEFAULT, or the old release's
    /// column-named INSERTs fail underneath the deploy.
    #[test]
    fn a_not_null_column_with_a_default_plans_an_add_with_both_clauses() {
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
        let catalog: Catalog = Catalog::from_entities(vec![tag]).unwrap();
        let live_cols: Vec<LiveColumn> = live_like(&catalog, "tag")
            .into_iter()
            .filter(|c| c.name != "kind" && c.name != "apply_min_role")
            .collect();
        let mut live = BTreeMap::new();
        live.insert("tags".to_string(), live_cols);
        live.insert("tags_history".to_string(), live_history());

        let plan = plan_migration(&catalog, Store::Postgres, &live);
        assert_eq!(plan.breaking, Vec::new(), "{:?}", plan.breaking);
        assert!(
            plan.statements.iter().any(|s| s.sql
                == "ALTER TABLE public.tags ADD COLUMN kind text NOT NULL DEFAULT 'user' CHECK (kind IN ('user', 'system'));"),
            "{:?}",
            plan.statements
        );
        assert!(
            plan.statements
                .iter()
                .any(|s| s.sql
                    == "ALTER TABLE public.tags ADD COLUMN apply_min_role text CHECK (apply_min_role IN ('steward', 'admin'));"),
            "{:?}",
            plan.statements
        );
    }

    const WEBHOOK_YAML: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../entities/webhook/entity.yaml"
    ));

    fn webhook_catalog() -> Catalog {
        Catalog::from_entities(vec![serde_norway::from_str(WEBHOOK_YAML).unwrap()]).unwrap()
    }

    /// Live columns exactly matching an entity's declared shape.
    fn live_like(catalog: &Catalog, name: &str) -> Vec<LiveColumn> {
        catalog
            .by_name(name)
            .unwrap()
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

    #[test]
    fn a_fresh_history_entity_plans_the_prelude_before_its_create() {
        let plan = plan_migration(&webhook_catalog(), Store::Postgres, &BTreeMap::new());
        assert_eq!(plan.statements.len(), 2, "{:?}", plan.statements);
        assert!(
            plan.statements[0]
                .sql
                .contains("FUNCTION public.er_history()"),
            "the er_history prelude must precede the trigger that calls it"
        );
        assert!(
            plan.statements[1]
                .sql
                .contains("CREATE TABLE IF NOT EXISTS public.webhooks (")
        );
        assert!(plan.statements[1].sql.contains("public.webhooks_history ("));
        assert_eq!(plan.breaking, Vec::new());
    }

    #[test]
    fn an_absent_companion_plans_prelude_plus_companion_only() {
        let catalog = webhook_catalog();
        let mut live = BTreeMap::new();
        live.insert("webhooks".to_string(), live_like(&catalog, "webhook"));

        let plan = plan_migration(&catalog, Store::Postgres, &live);
        assert_eq!(plan.statements.len(), 2, "{:?}", plan.statements);
        assert!(
            plan.statements[0]
                .sql
                .contains("FUNCTION public.er_history()")
        );
        assert!(plan.statements[1].sql.contains("public.webhooks_history ("));
        assert!(
            plan.statements[1]
                .sql
                .contains("TRIGGER er_history_webhooks")
        );
        assert!(
            !plan.statements[1].sql.contains("public.webhooks ("),
            "the entity table already exists; only the companion is created"
        );
        assert_eq!(plan.breaking, Vec::new());
    }

    #[test]
    fn a_present_companion_plans_nothing() {
        let catalog = webhook_catalog();
        let mut live = BTreeMap::new();
        live.insert("webhooks".to_string(), live_like(&catalog, "webhook"));
        // Existence is what the differ checks; the companion's shape is
        // generated DDL, corrected by the boot replay like indexes are.
        live.insert("webhooks_history".to_string(), live_history());

        let plan = plan_migration(&catalog, Store::Postgres, &live);
        assert!(plan.is_empty(), "{plan:?}");
    }

    #[test]
    fn a_lake_not_null_default_add_backfills_before_tightening() {
        let mut entity: Entity = serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/lake_schema_migration/entity.yaml"
        )))
        .unwrap();
        let live_cols = entity
            .columns
            .iter()
            .map(|column| LiveColumn {
                name: column.name.clone(),
                type_name: column.col_type.ducklake_type().to_string(),
                nullable: column.nullable,
                default: column.default.clone(),
            })
            .collect::<Vec<_>>();
        entity.columns.push(Column {
            name: "migration_state".to_string(),
            col_type: er_entity_spec::ColumnType::Varchar,
            nullable: false,
            description: "A migration probe.".to_string(),
            visibility: er_entity_spec::Visibility::Public,
            volatile: false,
            default: Some("'pending'".to_string()),
            serial: false,
            references: None,
            accepted_values: None,
        });
        let catalog = Catalog::from_entities(vec![entity]).unwrap();
        let live = BTreeMap::from([("schema_migrations".to_string(), live_cols)]);

        let plan = plan_migration(&catalog, Store::Duckdb, &live);
        assert!(plan.breaking.is_empty(), "{:?}", plan.breaking);
        assert_eq!(plan.statements.len(), 1, "{:?}", plan.statements);
        let sql = &plan.statements[0].sql;
        let add = sql.find("ADD COLUMN migration_state VARCHAR;").unwrap();
        let backfill = sql
            .find("UPDATE lake.main.schema_migrations SET migration_state = 'pending'")
            .unwrap();
        let default = sql.find("SET DEFAULT 'pending';").unwrap();
        let not_null = sql.find("SET NOT NULL;").unwrap();
        assert!(
            add < backfill && backfill < default && default < not_null,
            "{sql}"
        );
    }
}
