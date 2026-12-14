//! `er-entity-gen` — the emitters.
//!
//! Given a validated [`er_entity_spec::Catalog`], this crate produces every
//! generated artifact as deterministic text: the Rust module (struct +
//! `arrow_schema()`), the DuckLake DDL (via `er-schema`'s renderer), and the
//! TypeScript binding and reader. The one shared type map lives in these emitters
//! and nowhere else; the analyser's oracle (a later phase) is what proves the map
//! matches what the databases actually return.

// This crate is a text generator: building output with `push_str(&format!(...))`
// reads more clearly here than threading `write!` and its (impossible) errors
// through every emitter.
#![allow(clippy::format_push_string)]

// Public so a consumer can name a generated type the same way the emitters do.
// `er-server`'s OpenAPI coverage gate needs the entity-name -> struct-name
// mapping; deriving it a second time there is how the two would drift.
pub mod casing;
mod convert;
mod ddl;
mod erd;
mod pg_ddl;
mod rust;
mod typescript;
mod web_migrations;

use std::path::PathBuf;

use er_entity_spec::{Catalog, Entity, Language, Store, Wire};

pub use convert::{ConvertError, to_lake_table_spec};
pub use erd::{ErdError, emit_erd, validate_erweb_projection};
pub use web_migrations::{WebMigrationError, emit_web_migrations};

/// One generated file: a repo-relative path and its full contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedFile {
    /// The path relative to the repository root.
    pub path: PathBuf,
    /// The file's complete, newline-terminated contents.
    pub contents: String,
}

/// The complete set of files one generator run produces, in a stable order.
#[derive(Debug, Clone, Default)]
pub struct GeneratedTree {
    /// Every generated file.
    pub files: Vec<GeneratedFile>,
}

impl GeneratedTree {
    fn push(&mut self, path: impl Into<PathBuf>, contents: String) {
        self.files.push(GeneratedFile {
            path: path.into(),
            contents,
        });
    }
}

/// The static lake-read batch support module (typed Arrow extraction), emitted
/// verbatim into the generated crate whenever any entity emits Rust.
const BATCH_SUPPORT: &str = include_str!("../assets/batch.rs");
const EXECUTION_SUPPORT: &str = include_str!("../assets/execution.rs");

/// The DDL-ledger event triggers (functions + CREATE EVENT TRIGGER), emitted
/// when the catalog declares a postgres `ddl_log` entity. Applied OUTSIDE the
/// baseline (installation needs superuser/rds_superuser privileges).
const DDL_LOG_EVENT_TRIGGERS: &str = include_str!("../assets/pg_ddl_log.sql");
/// The history-trigger prelude (`public.er_history()`): baseline entry 0 when
/// any entity declares `history: true`, so the per-entity triggers it serves
/// always find it.
const HISTORY_PRELUDE: &str = include_str!("../assets/pg_history.sql");

/// The history-trigger prelude (`public.er_history()`), for callers that apply
/// companion DDL outside the baseline (the differ's migrate plan). Idempotent
/// (`CREATE OR REPLACE FUNCTION`).
#[must_use]
pub fn history_prelude() -> &'static str {
    HISTORY_PRELUDE
}

/// Where each kind of artifact is written, relative to the repository root.
const RUST_ENTITIES_DIR: &str = "rust/crates/er-entities/src";
const LAKE_DDL_DIR: &str = "rust/crates/er-entities/ddl/lake";
const PG_DDL_DIR: &str = "rust/crates/er-entities/ddl/postgres";
const TS_BINDINGS_DIR: &str = "frontend/src/lib/entities/bindings";
const TS_READERS_DIR: &str = "frontend/src/lib/entities/readers";

/// The generated-only destination directories (root-relative). Everything in
/// them is owned by `er-entity gen`; the CLI's check flags any file it did not
/// emit (an orphan from a deleted entity/statement). The generated ERD and rule
/// reference are single files in shared skill directories, so they cannot orphan.
pub const GENERATED_DIRS: &[&str] = &[
    RUST_ENTITIES_DIR,
    LAKE_DDL_DIR,
    PG_DDL_DIR,
    TS_BINDINGS_DIR,
    TS_READERS_DIR,
];

/// Generate every artifact the catalog's entities ask for, as an in-memory tree.
/// Writing it to disk (and the stale-output check) is the CLI's job.
pub fn generate(catalog: &Catalog) -> Result<GeneratedTree, ConvertError> {
    let mut tree = GeneratedTree::default();
    let mut rust_modules: Vec<&str> = Vec::new();

    for entity in catalog.entities() {
        if entity.has_language(Language::Rust) {
            tree.push(
                format!("{RUST_ENTITIES_DIR}/{}.rs", entity.name),
                rust::emit_module(entity)?,
            );
            rust_modules.push(&entity.name);
        }
        if entity.has_store(Store::Duckdb) {
            tree.push(
                format!("{LAKE_DDL_DIR}/{}.sql", entity.relation),
                format!("{}\n", ddl::emit_lake_ddl(entity)?),
            );
        }
        if entity.has_store(Store::Postgres) {
            tree.push(
                format!("{PG_DDL_DIR}/{}.sql", entity.relation),
                pg_ddl::emit_postgres_ddl(entity)?,
            );
        }
        // The TypeScript binding (the type) is emitted for every entity that lists
        // `typescript`; the Arrow reader additionally for entities on the Arrow
        // wire (the data lane). Control entities (json wire) get a binding only —
        // their control-lane routes are typed through schema.d.ts as well. The
        // generated `src/lib/entities/` directory is exempt from the frontend's
        // strict eslint/prettier, the way the generated Rust crate is exempt from
        // pedantic clippy.
        if entity.has_language(Language::Typescript)
            && (entity.has_wire(Wire::Arrow) || entity.has_wire(Wire::Json))
        {
            let type_name = casing::to_pascal_case(&entity.name);
            tree.push(
                format!("{TS_BINDINGS_DIR}/{type_name}.ts"),
                typescript::emit_binding(entity),
            );
            if entity.has_wire(Wire::Arrow) {
                tree.push(
                    format!("{TS_READERS_DIR}/{type_name}.ts"),
                    typescript::emit_reader(entity),
                );
            }
        }
    }

    // The control-plane baseline: every `public.*` table's DDL, FK-ordered, so a
    // fresh control database can be provisioned from the generated catalog (the
    // er-server boot applier) with no hand-written schema.
    let pg_entities = catalog.for_store(Store::Postgres);
    let has_ddl_log = pg_entities.iter().any(|e| e.name == "ddl_log");
    let has_history = pg_entities.iter().any(|e| e.generate.history);
    let mut extra_modules: Vec<&str> = Vec::new();
    if !pg_entities.is_empty() {
        tree.push(
            format!("{RUST_ENTITIES_DIR}/schema.rs"),
            emit_postgres_baseline(&pg_entities, has_ddl_log, has_history)?,
        );
        extra_modules.push("schema");
    }
    // The history prelude as a reviewable file beside the table DDL.
    if has_history {
        tree.push(
            format!("{PG_DDL_DIR}/_prelude.sql"),
            HISTORY_PRELUDE.to_string(),
        );
    }
    // The event-trigger DDL as a reviewable file beside the table DDL.
    if has_ddl_log {
        tree.push(
            format!("{PG_DDL_DIR}/_event_triggers.sql"),
            DDL_LOG_EVENT_TRIGGERS.to_string(),
        );
    }

    // The lake-read batch support module: typed extraction from DuckDB's Arrow
    // batches for the `returns: columns` row structs. Static text, carried as an
    // asset so the generated crate stays 100% generated.
    if !rust_modules.is_empty() {
        tree.push(
            format!("{RUST_ENTITIES_DIR}/batch.rs"),
            BATCH_SUPPORT.to_string(),
        );
        extra_modules.push("batch");
        tree.push(
            format!("{RUST_ENTITIES_DIR}/execution.rs"),
            EXECUTION_SUPPORT.to_string(),
        );
        extra_modules.push("execution");
    }

    // The compiled-in catalog: every entity's YAML embedded with `include_str!`
    // and parsed on demand, so the schema reconciler (boot, every lake job,
    // provisioning, the deploy's tenant sweep) compares a live store against the
    // committed entities without YAML files on disk.
    if !rust_modules.is_empty() {
        tree.push(
            format!("{RUST_ENTITIES_DIR}/catalog.rs"),
            emit_catalog_module(catalog),
        );
        extra_modules.push("catalog");
    }

    // The generated crate root, so `er-entities` is 100% generated: the clippy
    // suppressions a generated crate needs, plus one `pub mod` per entity.
    if !rust_modules.is_empty() {
        rust_modules.extend(extra_modules);
        tree.push(
            format!("{RUST_ENTITIES_DIR}/lib.rs"),
            emit_crate_root(&rust_modules),
        );
    }

    Ok(tree)
}

/// Order entities so a referenced relation precedes the relation that references
/// it (depth-first over column `references`), so `CREATE TABLE` applies without a
/// dangling foreign key. Cycles (none in practice) fall back to first-visit order.
fn topo_order<'a>(entities: &[&'a Entity]) -> Vec<&'a Entity> {
    use std::collections::{BTreeMap, BTreeSet};
    let by_rel: BTreeMap<&str, &'a Entity> =
        entities.iter().map(|e| (e.relation.as_str(), *e)).collect();
    let mut visited = BTreeSet::new();
    let mut ordered = Vec::new();

    fn visit<'a>(
        entity: &'a Entity,
        by_rel: &BTreeMap<&str, &'a Entity>,
        visited: &mut BTreeSet<String>,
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

/// Emit the generated `schema` module: the control-plane baseline as a slice of
/// per-entity Postgres DDL strings in FK-dependency order. The er-server boot
/// applier runs these to provision a fresh control database from the catalog.
fn emit_postgres_baseline(
    entities: &[&Entity],
    has_ddl_log: bool,
    has_history: bool,
) -> Result<String, ConvertError> {
    let mut out = String::from(
        "// @generated by er-entity-gen — DO NOT EDIT.\n\
         //! The control-plane baseline: every `public.*` table's table and constraint\n\
         //! DDL in foreign-key dependency order, plus a separate secondary-index\n\
         //! manifest for online creation on existing stores.\n\n",
    );
    out.push_str(
        "/// Each entry is one entity's table and constraint DDL, ordered so a referenced table\n\
         /// precedes the table that references it. Applied at boot by er-server.\n\
         pub const POSTGRES_BASELINE: &[&str] = &[\n",
    );
    if has_history {
        // Entry 0: the er_history() prelude, before any entity whose trigger
        // calls it.
        out.push_str("    r#\"");
        out.push_str(HISTORY_PRELUDE.trim_end());
        out.push_str("\"#,\n");
    }
    for entity in topo_order(entities) {
        let ddl = pg_ddl::emit_postgres_table_ddl(entity)?;
        out.push_str("    r#\"");
        out.push_str(ddl.trim_end());
        out.push_str("\"#,\n");
    }
    out.push_str("];\n\n");
    out.push_str(
        "/// One secondary index and its owning relation. Existing stores build these\n\
         /// CONCURRENTLY outside a transaction; fresh stores use ordinary CREATE INDEX.\n\
         #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n\
         pub struct PostgresIndex {\n\
             pub relation: &'static str,\n\
             pub name: &'static str,\n\
             pub sql: &'static str,\n\
         }\n\n\
         pub const POSTGRES_INDEXES: &[PostgresIndex] = &[\n",
    );
    for entity in topo_order(entities) {
        for index in &entity.indexes {
            out.push_str(&format!(
                "    PostgresIndex {{ relation: {:?}, name: {:?}, sql: r#\"{}\"# }},\n",
                entity.relation,
                index.name,
                pg_ddl::emit_index_ddl(entity, index).trim_end()
            ));
        }
        if entity.generate.history {
            for column in ["row_id", "changed_at"] {
                out.push_str(&format!(
                    "    PostgresIndex {{ relation: {:?}, name: {:?}, sql: r#\"CREATE INDEX IF NOT EXISTS {}_history_{} ON public.{}_history ({});\"# }},\n",
                    format!("{}_history", entity.relation),
                    format!("{}_history_{}", entity.relation, column),
                    entity.relation,
                    column,
                    entity.relation,
                    column
                ));
            }
        }
    }
    out.push_str("];\n");
    if has_ddl_log {
        out.push_str(
            "\n/// The DDL-ledger event triggers (functions + CREATE EVENT TRIGGER), applied\n\
             /// OUTSIDE the baseline by `ensure_event_triggers`: installation needs\n\
             /// superuser/rds_superuser, so boot applies it best-effort and production\n\
             /// installs it through the deploy migrate Job with the master DSN.\n\
             pub const POSTGRES_EVENT_TRIGGERS: &str = r#\"",
        );
        out.push_str(DDL_LOG_EVENT_TRIGGERS.trim_end());
        out.push_str("\"#;\n");
    }
    Ok(out)
}

/// How many `#` a raw string literal needs to carry `text` verbatim: one more
/// than the longest `"#####…` run inside it, and at least one so a bare `"` is
/// safe. Without this a `"#` anywhere in an entity's prose would close the
/// literal early and emit a generated file that does not compile.
fn raw_string_hashes(text: &str) -> usize {
    let mut longest = 0;
    let mut run = None::<usize>;
    for ch in text.chars() {
        match (ch, run) {
            ('"', _) => run = Some(0),
            ('#', Some(n)) => {
                run = Some(n + 1);
                longest = longest.max(n + 1);
            }
            _ => run = None,
        }
    }
    longest + 1
}

/// The compiled-in catalog module: every entity's YAML text inlined as a raw
/// string literal, and a `catalog()` that parses them into an
/// `er_entity_spec::Catalog`. The YAML is the same text `er-entity verify`
/// linted, so the structural check in `from_entities` is the only one repeated
/// at runtime.
///
/// The bytes are **inlined rather than embedded by path** on purpose. The cargo
/// workspace root is `rust/`, but `entities/` sits beside it at the repo root,
/// so embedding each YAML with a four-level-up relative path made the generated
/// crate depend on a file outside the workspace — which compiles locally and
/// fails in any build whose context is the workspace, as the `rust/`-context
/// image build did. Inlining keeps `er-entities` self-contained, which is what
/// this module's own header has always claimed. The
/// `no_embedded_asset_escapes_the_cargo_workspace` gate holds the line.
fn emit_catalog_module(catalog: &Catalog) -> String {
    let mut out = String::from(
        "// @generated by er-entity-gen — DO NOT EDIT.\n\
         //! The entity catalog compiled into the binary: every `entities/*/entity.yaml`\n\
         //! embedded at build time, so the schema reconciler can compare a live store\n\
         //! against the committed definitions without YAML files on disk.\n\n\
         /// Every entity's YAML source, by entity name, in catalog order.\n\
         pub const ENTITY_YAML: &[(&str, &str)] = &[\n",
    );
    for entity in catalog.entities() {
        // A catalog assembled from already-parsed entities carries no source
        // text; only `Catalog::load_dir` populates it, and `er-entity gen`
        // always loads from disk (and asserts the sources are complete before
        // writing), so a missing entry here cannot reach a committed artifact.
        let Some(yaml) = catalog.source(&entity.name) else {
            continue;
        };
        let hashes = "#".repeat(raw_string_hashes(yaml));
        out.push_str(&format!(
            "    (\"{name}\", r{hashes}\"{yaml}\"{hashes}),\n",
            name = entity.name,
        ));
    }
    out.push_str(
        "];\n\n\
         /// The catalog, parsed from [`ENTITY_YAML`].\n\
         ///\n\
         /// # Panics\n\
         /// Never in a built binary: the embedded YAML is the text `er-entity verify`\n\
         /// already parsed and linted at the commit this binary was built from.\n\
         #[must_use]\n\
         pub fn catalog() -> ::er_entity_spec::Catalog {\n\
         \x20   let entities = ENTITY_YAML\n\
         \x20       .iter()\n\
         \x20       .map(|(name, yaml)| {\n\
         \x20           ::serde_norway::from_str::<::er_entity_spec::Entity>(yaml)\n\
         \x20               .unwrap_or_else(|e| panic!(\"embedded entity {name} does not parse: {e}\"))\n\
         \x20       })\n\
         \x20       .collect();\n\
         \x20   ::er_entity_spec::Catalog::from_entities(entities)\n\
         \x20       .unwrap_or_else(|e| panic!(\"embedded catalog is incoherent: {e}\"))\n\
         }\n",
    );
    out
}

fn emit_crate_root(modules: &[&str]) -> String {
    let mut out = String::from(
        "// @generated by er-entity-gen — DO NOT EDIT.\n\
         //! The generated entity crate: one module per entity, each with its struct,\n\
         //! `arrow_schema()` and (in later phases) its typed query functions.\n\
         #![allow(clippy::all, clippy::pedantic, clippy::nursery)]\n\n",
    );
    for name in modules {
        out.push_str(&format!("pub mod {name};\n"));
    }
    out
}

/// Emit just the Rust module for one entity (used by tests and the CLI).
///
/// # Errors
/// Returns an error when the entity requests append for a list column that
/// duckdb-rs cannot bind.
pub fn emit_rust_module(entity: &Entity) -> Result<String, ConvertError> {
    rust::emit_module(entity)
}

/// Emit just the TypeScript binding for one entity.
#[must_use]
pub fn emit_ts_binding(entity: &Entity) -> String {
    typescript::emit_binding(entity)
}

/// Emit just the TypeScript reader for one entity.
#[must_use]
pub fn emit_ts_reader(entity: &Entity) -> String {
    typescript::emit_reader(entity)
}

pub use pg_ddl::{
    HISTORY_COMPANION_COLUMNS, HistoryColumn, emit_postgres_indexes, emit_postgres_table_ddl,
};

/// Emit just the lake DDL for one entity.
pub fn emit_lake_ddl(entity: &Entity) -> Result<String, ConvertError> {
    ddl::emit_lake_ddl(entity)
}

/// Emit just the Postgres DDL for one control-plane entity.
pub fn emit_postgres_ddl(entity: &Entity) -> Result<String, ConvertError> {
    pg_ddl::emit_postgres_ddl(entity)
}

/// Emit just the history companion + trigger for a `history: true` entity
/// (`None` otherwise) — the differ's migrate plan applies this when the entity
/// table exists but its companion does not.
#[must_use]
pub fn emit_history_companion_ddl(entity: &Entity) -> Option<String> {
    pg_ddl::emit_history_companion_ddl(entity)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The committed `golden_record` entity, compiled in so the oracle test fails
    /// if the YAML ever drifts from the live `er-schema` registry.
    const GOLDEN_YAML: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../entities/golden_record/entity.yaml"
    ));

    fn golden() -> Entity {
        serde_norway::from_str(GOLDEN_YAML).expect("golden_record entity parses")
    }

    #[test]
    fn postgres_entity_decoding_is_fallible() {
        let mut entity = golden();
        entity.generate.stores = vec![Store::Postgres];
        let module = emit_rust_module(&entity).unwrap();
        assert!(module.contains("pub fn from_postgres_row("));
        assert!(module.contains("id: row.try_get(\"id\")?,"));
        assert!(!module.contains("id: row.get(\"id\"),"));
    }

    #[test]
    fn json_visibility_projects_wire_types_without_changing_storage() {
        let mut entity = golden();
        let internal = entity
            .columns
            .iter_mut()
            .find(|c| c.name == "given_name")
            .unwrap();
        internal.visibility = er_entity_spec::Visibility::Internal;
        let module = emit_rust_module(&entity).unwrap();
        let (row, wire) = module
            .split_once("pub struct GoldenRecordWire")
            .expect("JSON wire emitted");
        assert!(row.contains("pub given_name:"));
        assert!(
            !row.split("#[derive")
                .nth(1)
                .unwrap()
                .split(']')
                .next()
                .unwrap()
                .contains("ToSchema")
        );
        let wire_fields = wire.split('}').next().unwrap();
        assert!(!wire_fields.contains("given_name"));
        assert!(
            wire_fields.find("pub id:").unwrap()
                < wire_fields.find("pub survivorship_version:").unwrap()
        );
        assert!(module.contains("#[schema(as = GoldenRecord)]"));
        assert!(module.contains("impl From<&GoldenRecord> for GoldenRecordWire"));
        assert!(!module.contains("given_name: row.given_name"));
        assert!(
            module.contains("Field::new(\"given_name\""),
            "Arrow storage schema retains internal columns"
        );
        assert!(!emit_ts_binding(&entity).contains("given_name"));
        assert!(!emit_ts_reader(&entity).contains("given_name"));
        let public = golden();
        assert_eq!(
            emit_lake_ddl(&entity).unwrap(),
            emit_lake_ddl(&public).unwrap()
        );
        entity.generate.wire.retain(|w| *w != Wire::Json);
        let storage = emit_rust_module(&entity).unwrap();
        assert!(!storage.contains("ToSchema"));
        assert!(!storage.contains("GoldenRecordWire"));
        assert!(emit_ts_binding(&entity).contains("given_name"));
        assert!(emit_ts_reader(&entity).contains("given_name"));
    }

    #[test]
    fn golden_record_columns_match_the_registry() {
        let spec = to_lake_table_spec(&golden()).expect("converts to a lake spec");
        let registry = er_schema::model::all_specs()
            .into_iter()
            .find(|s| s.name == "golden_records")
            .expect("golden_records is in the registry");
        assert_eq!(
            spec.columns, registry.columns,
            "the golden_record entity's columns must equal the er-schema registry's golden_records"
        );
    }

    /// Every committed lake entity must match the live er-schema registry for the
    /// relation of the same name — the oracle that keeps the entity YAML and the
    /// hand-built registry from drifting as the golden marts move to entity
    /// ownership.
    #[test]
    fn every_lake_entity_matches_the_registry() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        let specs = er_schema::model::all_specs();
        for entity in catalog.entities() {
            if !entity.has_store(er_entity_spec::Store::Duckdb) {
                continue;
            }
            let spec = to_lake_table_spec(entity).expect("converts to a lake spec");
            let registry = specs
                .iter()
                .find(|s| s.name == entity.relation)
                .unwrap_or_else(|| panic!("relation {} is not in the registry", entity.relation));
            assert_eq!(
                spec.columns, registry.columns,
                "entity {} columns differ from the registry's {}",
                entity.name, entity.relation
            );
        }
    }

    /// The completeness direction of the oracle above: every stage-materialised
    /// registry relation is declared as a lake entity, so a relation can never
    /// again live only in the hand-built registry (the dbt-era shape).
    #[test]
    fn every_stage_relation_is_an_entity() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        for relation in er_schema::model::stage_owned() {
            let entity = catalog
                .entities()
                .iter()
                .find(|e| e.relation == relation && e.has_store(er_entity_spec::Store::Duckdb));
            assert!(
                entity.is_some(),
                "stage-materialised relation {relation} has no lake entity"
            );
        }
    }

    #[test]
    fn job_postgres_ddl_has_constraints_and_widened_integers() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        let job = catalog.by_name("job").expect("job entity");
        let ddl = emit_postgres_ddl(job).expect("renders Postgres DDL");
        assert!(ddl.contains("CREATE TABLE IF NOT EXISTS public.jobs ("));
        assert!(ddl.contains("org_id text NOT NULL REFERENCES orgs(id)"));
        assert!(ddl.contains("params jsonb NOT NULL DEFAULT '{}'::jsonb"));
        // The five 32-bit columns are widened to bigint (the vocabulary has no i32).
        assert!(ddl.contains("priority bigint NOT NULL DEFAULT 0"));
        assert!(ddl.contains("attempt bigint NOT NULL DEFAULT 0"));
        assert!(ddl.contains("max_attempts bigint NOT NULL DEFAULT 3"));
        assert!(ddl.contains("PRIMARY KEY (id)"));
        assert!(ddl.contains(
            "CREATE UNIQUE INDEX IF NOT EXISTS jobs_idempotency ON public.jobs (org_id, idempotency_key) WHERE idempotency_key IS NOT NULL;"
        ));
    }

    #[test]
    fn org_state_renders_an_accepted_values_check() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        let org = catalog.by_name("org").expect("org entity");
        let ddl = emit_postgres_ddl(org).expect("renders Postgres DDL");
        assert!(ddl.contains(
            "state text NOT NULL DEFAULT 'active' CHECK (state IN ('provisioning', 'active', 'suspended', 'purging'))"
        ));
        assert!(ddl.contains("active_config_version bigint"));
    }

    #[test]
    fn accepted_values_reach_rust_typescript_and_openapi_constraints() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        let dataset = catalog.by_name("dataset").expect("dataset entity");
        let rust = emit_rust_module(dataset).expect("Rust emits");
        assert!(rust.contains("#[schema(schema_with = dataset_entity_type_schema)]"));
        assert!(rust.contains("fn dataset_entity_type_schema()"));
        assert!(rust.contains("deserialize_dataset_entity_type"));
        assert!(rust.contains("\"person\" | \"account\" => Ok(value)"));

        let typescript = emit_ts_binding(dataset);
        assert!(typescript.contains(
            "export type DatasetEntityType = (typeof DATASET_ENTITY_TYPE_VALUES)[number]"
        ));
        assert!(typescript.contains("entity_type: DatasetEntityType;"));
        assert!(typescript.contains("export function parseDataset(value: unknown): Dataset"));
        assert!(!typescript.contains("as Dataset"));

        let org = catalog.by_name("org").expect("org entity");
        let rust = emit_rust_module(org).expect("Rust emits");
        assert!(rust.contains(
            "SchemaType::Array(vec![::utoipa::openapi::schema::Type::String, ::utoipa::openapi::schema::Type::Null])"
        ));
    }

    #[test]
    fn arrow_readers_enforce_required_values_and_parse_json() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        let golden = catalog.by_name("golden_record").expect("golden entity");
        let reader = emit_ts_reader(golden);
        assert!(reader.contains("id: required value is null"));
        assert!(reader.contains("metadata: ((v) => (v == null ? null : readJson(v)))"));
        assert!(!reader.contains("as GoldenRecord"));
    }

    #[test]
    fn postgres_baseline_is_fk_ordered_and_covers_every_control_table() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        let pg = catalog.for_store(er_entity_spec::Store::Postgres);
        let baseline = emit_postgres_baseline(&pg, true, true).expect("baseline renders");
        // Every control table is present …
        for entity in &pg {
            assert!(
                baseline.contains(&format!(
                    "CREATE TABLE IF NOT EXISTS public.{}",
                    entity.relation
                )),
                "baseline is missing {}",
                entity.relation
            );
        }
        // … and orgs (the FK target of the others) is created before a referrer.
        let orgs = baseline.find("public.orgs (").expect("orgs present");
        let jobs = baseline.find("public.jobs (").expect("jobs present");
        assert!(orgs < jobs, "orgs must precede jobs (it is the FK target)");
        let indexes = baseline
            .find("pub const POSTGRES_INDEXES")
            .expect("a separate index manifest");
        assert!(!baseline[..indexes].contains("CREATE UNIQUE INDEX"));
        assert!(baseline[indexes..].contains("jobs_one_active_per_dataset"));
        assert!(baseline[indexes..].contains("webhooks_history_row_id"));
        // The DDL-ledger event triggers ride beside (not inside) the baseline.
        assert!(baseline.contains("pub const POSTGRES_EVENT_TRIGGERS"));
        assert!(baseline.contains("CREATE EVENT TRIGGER er_ddl_audit_end"));
    }

    #[test]
    fn audit_log_serial_id_renders_bigserial_but_the_struct_is_i64() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities");
        let catalog = er_entity_spec::Catalog::load_dir(dir).expect("entities load");
        let audit = catalog.by_name("audit_log").expect("audit_log entity");
        // Postgres DDL: the serial bigint renders as bigserial.
        let ddl = emit_postgres_ddl(audit).expect("renders Postgres DDL");
        assert!(ddl.contains("id bigserial NOT NULL"), "{ddl}");
        assert!(ddl.contains("PRIMARY KEY (id)"));
        assert!(ddl.contains("detail jsonb NOT NULL DEFAULT '{}'::jsonb"));
        // The struct keeps the plain bigint (i64) — serial is a DDL-only decoration.
        let module = emit_rust_module(audit).expect("emits Rust module");
        assert!(module.contains("pub id: i64,"), "{module}");
    }

    #[test]
    fn golden_record_lake_ddl_renders() {
        let ddl = emit_lake_ddl(&golden()).expect("renders DDL");
        assert!(ddl.starts_with("CREATE TABLE IF NOT EXISTS lake.main.golden_records ("));
        assert!(ddl.contains("  id VARCHAR NOT NULL"));
        assert!(ddl.contains("  given_name VARCHAR,"));
        assert!(ddl.contains("  birth_date DATE,"));
        assert!(ddl.contains("  metadata JSON,"));
        assert!(ddl.contains("  survivorship_version VARCHAR NOT NULL"));
        assert!(ddl.contains("  assembled_at TIMESTAMP NOT NULL"));
    }

    #[test]
    fn rust_module_has_struct_and_arrow_schema() {
        let module = emit_rust_module(&golden()).expect("emits Rust module");
        assert!(module.contains("pub struct GoldenRecord {"));
        assert!(module.contains("pub id: String,"));
        assert!(module.contains("pub given_name: Option<String>,"));
        assert!(module.contains("pub birth_date: Option<::chrono::NaiveDate>,"));
        assert!(module.contains("pub assembled_at: ::chrono::DateTime<::chrono::Utc>,"));
        assert!(module.contains("pub const KEY: &'static [&'static str] = &[\"id\"];"));
        assert!(module.contains("pub fn arrow_schema() -> ::arrow::datatypes::Schema {"));
        assert!(module.contains(
            "Field::new(\"assembled_at\", DataType::Timestamp(TimeUnit::Microsecond, None), false)"
        ));
        assert!(module.contains("\"er.schema_version\".to_string(), \"1\".to_string()"));
    }

    #[test]
    fn ts_binding_maps_the_type_vocabulary() {
        let binding = emit_ts_binding(&golden());
        assert!(binding.contains("export interface GoldenRecord {"));
        assert!(binding.contains("  id: string;"));
        assert!(binding.contains("  given_name: string | null;"));
        assert!(binding.contains("  birth_date: string | null;"));
        assert!(binding.contains("  metadata: unknown;"));
        assert!(binding.contains("  assembled_at: string;"));
    }

    #[test]
    fn ts_reader_checks_version_and_required_columns() {
        let reader = emit_ts_reader(&golden());
        assert!(reader.contains("export function readGoldenRecord(table: Table): GoldenRecord[]"));
        assert!(reader.contains("const EXPECTED_VERSION = \"1\";"));
        assert!(reader.contains("\"given_name\""));
        assert!(reader.contains("readTimestamp"));
    }

    #[test]
    fn generate_produces_the_expected_tree_for_golden() {
        let catalog = Catalog::from_entities(vec![golden()]).expect("valid catalog");
        let tree = generate(&catalog).expect("generates");
        let paths: Vec<String> = tree
            .files
            .iter()
            .map(|f| f.path.to_string_lossy().into_owned())
            .collect();
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("er-entities/src/golden_record.rs"))
        );
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("er-entities/ddl/lake/golden_records.sql"))
        );
        assert!(paths.iter().any(|p| p.ends_with("er-entities/src/lib.rs")));
        // The data-lane golden_record gets both a binding and an Arrow reader.
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("entities/bindings/GoldenRecord.ts"))
        );
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("entities/readers/GoldenRecord.ts"))
        );
    }

    #[test]
    fn append_list_column_returns_an_error_without_a_lint_pass() {
        let mut entity: Entity = serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/raw_record/entity.yaml"
        )))
        .unwrap();
        entity.columns[0].col_type = er_entity_spec::ColumnType::ListVarchar;
        let catalog = Catalog::from_entities(vec![entity.clone()]).unwrap();
        assert!(matches!(
            emit_rust_module(&entity),
            Err(ConvertError::UnsupportedAppendColumn { column, .. }) if column == "id"
        ));
        assert!(matches!(
            generate(&catalog),
            Err(ConvertError::UnsupportedAppendColumn { column, .. }) if column == "id"
        ));
    }

    #[test]
    fn raw_string_hashes_clears_the_longest_quote_hash_run() {
        // Nothing to escape: one `#` is still the floor, so a bare `"` in the
        // text cannot close the literal.
        assert_eq!(raw_string_hashes("description: plain"), 1);
        assert_eq!(raw_string_hashes("a \" quote"), 1);
        // Only a `"` *followed by* `#`s constrains the delimiter.
        assert_eq!(raw_string_hashes("a # comment"), 1);
        assert_eq!(raw_string_hashes("ends with \"#"), 2);
        assert_eq!(raw_string_hashes("\"### three"), 4);
        // The longest run wins, wherever it sits.
        assert_eq!(raw_string_hashes("\"## then \"# then \"####"), 5);
        // A `#` run broken by any other character does not count.
        assert_eq!(raw_string_hashes("\"#x##"), 2);
    }

    #[test]
    fn catalog_module_inlines_the_source_yaml_and_round_trips() {
        // `from_entities` carries no source text, so the inlining path needs a
        // catalog loaded from disk: write one entity out and read it back.
        let dir = std::env::temp_dir().join(format!(
            "er-entity-gen-catalog-{}-{}",
            std::process::id(),
            line!()
        ));
        let entity_dir = dir.join("golden_record");
        std::fs::create_dir_all(&entity_dir).expect("temp entity dir");
        let yaml = GOLDEN_YAML;
        std::fs::write(entity_dir.join("entity.yaml"), yaml).expect("write entity");
        let catalog = Catalog::load_dir(&dir).expect("loads");
        let module = emit_catalog_module(&catalog);
        std::fs::remove_dir_all(&dir).ok();

        assert!(
            !module.contains("include_str!"),
            "the catalog module must not reach outside the cargo workspace"
        );
        assert!(
            module.contains("kind: entity"),
            "the YAML text itself must be inlined, got:\n{module}"
        );
        // The inlined text is the committed text, byte for byte.
        assert!(module.contains(yaml.trim_end()));
    }
}
