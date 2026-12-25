//! `er-sql-check` — the static analyser.
//!
//! Loads the statement and function YAML, rewrites what DataFusion cannot plan,
//! plans each statement against a two-store catalog built from the entities,
//! runs the E0xx passes, and emits the typed query functions and the oracle.
//! The local planner module owns the SQL type vocabulary, DataFusion provider,
//! and DuckDB function stubs.

mod analyze;
mod catalog;
mod emit;
mod index_advice;
mod manifest;
mod plan;
mod planner;
mod rewrite;
mod stage;
mod statement;

pub use analyze::{Diagnostic, analyze_catalog, analyze_statement};
pub use catalog::build_store_catalog;
pub use datafusion_expr::sqlparser;
pub use emit::{emit_query_modules, normalized_sql};
pub use index_advice::{
    IndexAbstention, IndexAdviceReport, IndexCandidate, index_advice, render_index_advice,
    render_index_advice_json,
};
pub use manifest::{
    ManifestParam, ManifestReturnColumn, ManifestStatement, StatementManifest,
    emit_statement_manifest, statement_manifest,
};
pub use plan::parse_and_plan;
pub(crate) use planner::plan_statement;
pub use planner::{
    ColumnProvenance, FloatBitWidth, FunctionRegistry, IntBitWidth, Nullability, RelSchema,
    SchemaCatalog, SqlProvider, SqlType, TypedColumn, UserFunctionStub,
};
pub use rewrite::{
    Rewritten, rewrite_dictionary_lambdas, rewrite_json_casts, rewrite_lake, rewrite_map_subscript,
    rewrite_metadata_lambdas, strip_named_args,
};
pub use stage::build_lake_stage_catalog;
pub use statement::{
    LoadedStatement, Mode, Operation, Pin, ReturnColumn, Returns, Scope, StatementParam, StmtError,
    load_statements, operation_for_folder,
};
