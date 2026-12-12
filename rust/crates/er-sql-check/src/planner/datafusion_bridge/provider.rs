//! DataFusion `ContextProvider` for the analyser's schema catalog.
//!
//! Resolves table names, UDF signatures, aggregate functions, and window
//! functions during planning.

use std::collections::HashMap;
use std::sync::Arc;

use arrow::datatypes::{Field, Schema, SchemaRef};
use datafusion_common::config::ConfigOptions;
use datafusion_common::{DFSchema, Result as DFResult, plan_err};
use datafusion_expr::planner::{ExprPlanner, PlannerResult, RawDictionaryExpr, RawFieldAccessExpr};
use datafusion_expr::{AggregateUDF, Expr, GetFieldAccess, ScalarUDF, TableSource, WindowUDF};
use datafusion_sql::TableReference;
use datafusion_sql::planner::ContextProvider;

use crate::planner::datafusion_bridge::functions;
use crate::planner::datafusion_bridge::types::sql_type_to_arrow;
use crate::planner::schema::{RelSchema, SchemaCatalog};
use crate::planner::types::Nullability;

/// A DataFusion [`ExprPlanner`] for the DuckDB-specific expression forms the engine's
/// stage SQL uses that DataFusion has no builder for: `MAP { k: v, .. }` literals and
/// map/struct subscript field access (`m[key].field`). Each is wrapped in a
/// text-returning scalar stub that KEEPS its argument expressions — so the columns
/// inside the map or the subscript are still resolved against the schema — while
/// giving the construct a type the rest of the plan can carry. This lets the analyser
/// plan, and therefore validate, stage SQL built around DuckDB maps.
#[derive(Debug)]
struct DuckDbExprPlanner {
    map: Arc<ScalarUDF>,
    field: Arc<ScalarUDF>,
    array: Arc<ScalarUDF>,
}

impl DuckDbExprPlanner {
    fn new() -> Self {
        Self {
            map: functions::variadic_text_stub("__er_map"),
            field: functions::variadic_text_stub("__er_field_access"),
            array: functions::variadic_list_stub("__er_array"),
        }
    }
}

impl ExprPlanner for DuckDbExprPlanner {
    fn plan_make_map(&self, args: Vec<Expr>) -> DFResult<PlannerResult<Vec<Expr>>> {
        Ok(PlannerResult::Planned(self.map.call(args)))
    }

    fn plan_array_literal(
        &self,
        exprs: Vec<Expr>,
        _schema: &DFSchema,
    ) -> DFResult<PlannerResult<Vec<Expr>>> {
        Ok(PlannerResult::Planned(self.array.call(exprs)))
    }

    fn plan_dictionary_literal(
        &self,
        expr: RawDictionaryExpr,
        _schema: &DFSchema,
    ) -> DFResult<PlannerResult<RawDictionaryExpr>> {
        let mut args = Vec::with_capacity(expr.keys.len() + expr.values.len());
        for (k, v) in expr.keys.into_iter().zip(expr.values) {
            args.push(k);
            args.push(v);
        }
        Ok(PlannerResult::Planned(self.map.call(args)))
    }

    fn plan_field_access(
        &self,
        expr: RawFieldAccessExpr,
        _schema: &DFSchema,
    ) -> DFResult<PlannerResult<RawFieldAccessExpr>> {
        let mut args = vec![expr.expr];
        match expr.field_access {
            GetFieldAccess::ListIndex { key } => args.push(*key),
            GetFieldAccess::ListRange {
                start,
                stop,
                stride,
            } => {
                args.push(*start);
                args.push(*stop);
                args.push(*stride);
            }
            // A named struct field is a literal name — nothing to resolve.
            GetFieldAccess::NamedStructField { .. } => {}
        }
        Ok(PlannerResult::Planned(self.field.call(args)))
    }
}

/// Metadata for a user-defined scalar function stub to register in the DataFusion context.
///
/// Function names are case-insensitive — internally normalized to uppercase for lookup.
#[derive(Debug, Clone)]
pub struct UserFunctionStub {
    name: String,
    arg_types: Vec<String>,
    return_type: String,
}

impl UserFunctionStub {
    /// Create a new user function stub.
    ///
    /// Returns `None` if the name is empty.
    pub fn new(
        name: impl Into<String>,
        arg_types: Vec<String>,
        return_type: impl Into<String>,
    ) -> Option<Self> {
        let name = name.into();
        if name.is_empty() {
            return None;
        }
        Some(Self {
            name,
            arg_types,
            return_type: return_type.into(),
        })
    }

    /// Function name
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Argument SQL type strings
    pub fn arg_types(&self) -> &[String] {
        &self.arg_types
    }

    /// Return SQL type string
    pub fn return_type(&self) -> &str {
        &self.return_type
    }
}

/// Pre-built function registry for reuse across provider instances.
pub struct FunctionRegistry {
    scalars: HashMap<String, Arc<ScalarUDF>>,
    aggregates: HashMap<String, Arc<AggregateUDF>>,
    windows: HashMap<String, Arc<WindowUDF>>,
}

impl FunctionRegistry {
    /// Build the base DuckDB function registry (no user-defined functions).
    pub fn new() -> Self {
        Self::with_user_functions(&[])
    }

    /// Build a function registry with additional user-defined scalar stubs.
    pub fn with_user_functions(user_functions: &[UserFunctionStub]) -> Self {
        let mut scalars: HashMap<String, Arc<ScalarUDF>> = functions::duckdb_scalar_udfs()
            .into_iter()
            .map(|f| (f.name().to_uppercase(), f))
            .collect();
        let aggregates: HashMap<String, Arc<AggregateUDF>> = functions::duckdb_aggregate_udfs()
            .into_iter()
            .map(|f| (f.name().to_uppercase(), f))
            .collect();
        let windows: HashMap<String, Arc<WindowUDF>> = functions::duckdb_window_udfs()
            .into_iter()
            .map(|f| (f.name().to_uppercase(), f))
            .collect();

        for uf in user_functions {
            let udf = functions::make_user_scalar_udf(uf.name(), uf.arg_types(), uf.return_type());
            scalars.insert(uf.name().to_uppercase(), udf);
        }

        Self {
            scalars,
            aggregates,
            windows,
        }
    }
}

impl Default for FunctionRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// A `ContextProvider` backed by a `SchemaCatalog`.
///
/// Arrow schemas are pre-computed at construction time so table lookup does not
/// repeat the SQL-to-Arrow conversion.
pub struct SqlProvider<'a> {
    arrow_schemas: HashMap<String, SchemaRef>,
    lowercase_schemas: HashMap<String, SchemaRef>,
    config: ConfigOptions,
    registry: &'a FunctionRegistry,
    expr_planners: Vec<Arc<dyn ExprPlanner>>,
}

impl<'a> SqlProvider<'a> {
    /// Create a provider from a schema catalog and function registry.
    ///
    /// Eagerly converts every `RelSchema` in the catalog to an Arrow
    /// `SchemaRef` so that `get_table_source` lookups are O(1) HashMap
    /// hits with no per-call allocation.
    pub fn new(catalog: &SchemaCatalog, registry: &'a FunctionRegistry) -> Self {
        let arrow_schemas: HashMap<String, SchemaRef> = catalog
            .iter()
            .map(|(name, schema)| (name.clone(), Self::rel_schema_to_arrow(schema)))
            .collect();
        let lowercase_schemas: HashMap<String, SchemaRef> = arrow_schemas
            .iter()
            .map(|(k, v)| (k.to_lowercase(), Arc::clone(v)))
            .collect();
        Self {
            arrow_schemas,
            lowercase_schemas,
            config: ConfigOptions::default(),
            registry,
            expr_planners: vec![Arc::new(DuckDbExprPlanner::new())],
        }
    }

    /// Candidate catalog keys for a table reference, most-qualified first:
    /// `catalog.schema.table`, `schema.table`, then the bare `table`. A
    /// store-qualified catalog matches on the first form; a bare-name catalog
    /// matches on the last, so both namings resolve through one path.
    fn lookup_candidates(name: &TableReference) -> Vec<String> {
        let table = name.table();
        let mut candidates = Vec::with_capacity(3);
        if let (Some(catalog), Some(schema)) = (name.catalog(), name.schema()) {
            candidates.push(format!("{catalog}.{schema}.{table}"));
        }
        if let Some(schema) = name.schema() {
            candidates.push(format!("{schema}.{table}"));
        }
        candidates.push(table.to_string());
        candidates
    }

    /// Convert a RelSchema to an Arrow SchemaRef
    fn rel_schema_to_arrow(schema: &RelSchema) -> SchemaRef {
        let fields: Vec<Field> = schema
            .columns
            .iter()
            .map(|col| {
                let arrow_type = sql_type_to_arrow(&col.sql_type);
                let nullable = !matches!(col.nullability, Nullability::NotNull);
                Field::new(&col.name, arrow_type, nullable)
            })
            .collect();
        Arc::new(Schema::new(fields))
    }
}

/// Minimal table source backed by an Arrow schema
struct LogicalTableSource {
    schema: SchemaRef,
}

impl TableSource for LogicalTableSource {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }
}

impl ContextProvider for SqlProvider<'_> {
    fn get_table_source(&self, name: TableReference) -> DFResult<Arc<dyn TableSource>> {
        // Resolve from most-qualified to least: a store-qualified catalog (keyed
        // by e.g. `lake.main.golden_records` or `public.jobs`) matches on the full
        // `catalog.schema.table`, while a single-namespace catalog keyed by bare
        // model names still matches on `table` alone. Each candidate is tried
        // case-sensitively, then case-insensitively.
        for candidate in Self::lookup_candidates(&name) {
            if let Some(arrow_schema) = self.arrow_schemas.get(&candidate) {
                return Ok(Arc::new(LogicalTableSource {
                    schema: Arc::clone(arrow_schema),
                }));
            }
            if let Some(arrow_schema) = self.lowercase_schemas.get(&candidate.to_lowercase()) {
                return Ok(Arc::new(LogicalTableSource {
                    schema: Arc::clone(arrow_schema),
                }));
            }
        }

        let table_name = name.table();
        plan_err!("Table not found: {table_name}")
    }

    fn get_function_meta(&self, name: &str) -> Option<Arc<ScalarUDF>> {
        self.registry.scalars.get(&name.to_uppercase()).cloned()
    }

    fn get_aggregate_meta(&self, name: &str) -> Option<Arc<AggregateUDF>> {
        self.registry.aggregates.get(&name.to_uppercase()).cloned()
    }

    fn get_window_meta(&self, name: &str) -> Option<Arc<WindowUDF>> {
        self.registry.windows.get(&name.to_uppercase()).cloned()
    }

    fn get_variable_type(&self, _variable_names: &[String]) -> Option<arrow::datatypes::DataType> {
        None
    }

    fn options(&self) -> &ConfigOptions {
        &self.config
    }

    fn udf_names(&self) -> Vec<String> {
        self.registry.scalars.keys().cloned().collect()
    }

    fn udaf_names(&self) -> Vec<String> {
        self.registry.aggregates.keys().cloned().collect()
    }

    fn udwf_names(&self) -> Vec<String> {
        self.registry.windows.keys().cloned().collect()
    }

    fn get_expr_planners(&self) -> &[Arc<dyn ExprPlanner>] {
        &self.expr_planners
    }
}

#[cfg(test)]
#[path = "provider_test.rs"]
mod tests;
