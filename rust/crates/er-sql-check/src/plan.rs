//! Parsing and planning a single statement against the analyser catalog through
//! the local `plan_statement` entry point (a pre-parsed AST, so a rewrite step can
//! run first). sqlparser is used only through `crate::sqlparser` — DataFusion's
//! bundled parser — never the standalone crate.

use crate::sqlparser::dialect::Dialect;
use crate::sqlparser::parser::Parser;
use crate::{SqlProvider, plan_statement};
use datafusion_expr::LogicalPlan;

/// Parse one statement with the given dialect and plan it against the provider.
/// Errors are returned as strings for now; the typed diagnostics land with the
/// pass framework.
pub fn parse_and_plan(
    sql: &str,
    dialect: &dyn Dialect,
    provider: &SqlProvider,
) -> Result<LogicalPlan, String> {
    let mut statements =
        Parser::parse_sql(dialect, sql).map_err(|e| format!("parse error: {e}"))?;
    if statements.len() != 1 {
        return Err(format!(
            "expected exactly one SQL statement, parsed {}",
            statements.len()
        ));
    }
    let stmt = statements.remove(0);
    plan_statement(stmt, provider).map_err(|e| format!("plan error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FunctionRegistry;
    use crate::build_store_catalog;
    use crate::sqlparser::dialect::DuckDbDialect;
    use er_entity_spec::{Catalog, Store};

    const GOLDEN_YAML: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../entities/golden_record/entity.yaml"
    ));

    fn golden_catalog() -> Catalog {
        Catalog::from_entities(vec![serde_norway::from_str(GOLDEN_YAML).unwrap()]).unwrap()
    }

    /// Plan a lake SQL string against the golden catalog, returning the field count
    /// or the error string. Applies the lake rewrite (strip `AT (VERSION => ..)`)
    /// first, exactly as the analyser will.
    fn plan(sql: &str) -> Result<usize, String> {
        let cat = build_store_catalog(&golden_catalog(), Store::Duckdb);
        let registry = FunctionRegistry::new();
        let provider = SqlProvider::new(&cat, &registry);
        let dialect = DuckDbDialect {};
        let rewritten = crate::rewrite_lake(sql);
        parse_and_plan(&rewritten.sql, &dialect, &provider).map(|p| p.schema().fields().len())
    }

    #[test]
    fn probe_baseline_select() {
        assert_eq!(
            plan("SELECT id, given_name FROM lake.main.golden_records"),
            Ok(2)
        );
    }

    #[test]
    fn rejects_multiple_statements_before_planning() {
        let err = plan("SELECT id FROM lake.main.golden_records; SELECT * FROM missing_table")
            .unwrap_err();
        assert!(err.contains("exactly one SQL statement"), "{err}");
    }

    #[test]
    fn probe_full_projection() {
        let sql = "SELECT id, given_name, family_name, email, phone_e164, addr_number, \
                   addr_street, addr_unit, addr_city, addr_region, addr_postal, birth_date, \
                   metadata, survivorship_version, assembled_at \
                   FROM lake.main.golden_records";
        assert_eq!(plan(sql), Ok(15));
    }

    #[test]
    fn probe_keyset_and_limit_with_placeholders() {
        let sql = "SELECT id FROM lake.main.golden_records \
                   WHERE ($after IS NULL OR id > $after) \
                   ORDER BY id LIMIT $limit";
        let r = plan(sql);
        assert!(r.is_ok(), "keyset+limit did not plan: {r:?}");
    }

    #[test]
    fn probe_concat_coalesce_ilike() {
        let sql = "SELECT id FROM lake.main.golden_records \
                   WHERE ($q IS NULL OR (coalesce(given_name, '') || ' ' || coalesce(family_name, '') \
                   || ' ' || coalesce(email, '')) ILIKE $q ESCAPE '\\')";
        let r = plan(sql);
        assert!(r.is_ok(), "concat/coalesce/ilike did not plan: {r:?}");
    }

    #[test]
    fn at_version_plans_after_rewrite() {
        // sqlparser 0.59 cannot parse `AT (VERSION => ..)`, so the lake rewrite
        // strips it textually before planning. The `plan` helper applies it.
        let sql = "SELECT id, given_name FROM lake.main.golden_records AT (VERSION => $snapshot) \
                   WHERE ($after IS NULL OR id > $after) ORDER BY id LIMIT $limit";
        let r = plan(sql);
        assert_eq!(r, Ok(2), "full lake read did not plan after rewrite: {r:?}");
    }
}
