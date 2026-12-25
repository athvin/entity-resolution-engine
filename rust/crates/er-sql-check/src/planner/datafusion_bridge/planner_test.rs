use super::*;
use crate::planner::datafusion_bridge::provider::FunctionRegistry;
use crate::planner::error::{PlannerError, PlannerResult};
use crate::planner::schema::{RelSchema, SchemaCatalog};
use crate::planner::types::{IntBitWidth, Nullability, SqlType, TypedColumn};
use datafusion_expr::sqlparser::dialect::DuckDbDialect;
use datafusion_expr::sqlparser::parser::Parser;
use std::collections::HashMap;
use std::sync::Arc;

fn column(name: &str, sql_type: SqlType, nullability: Nullability) -> TypedColumn {
    TypedColumn {
        name: name.to_string(),
        source_table: None,
        sql_type,
        nullability,
        provenance: vec![],
    }
}

fn make_catalog() -> SchemaCatalog {
    let mut catalog: SchemaCatalog = HashMap::new();
    catalog.insert(
        "orders".to_string(),
        Arc::new(RelSchema::new(vec![
            column(
                "id",
                SqlType::Integer {
                    bits: IntBitWidth::I32,
                },
                Nullability::NotNull,
            ),
            column(
                "customer_id",
                SqlType::Integer {
                    bits: IntBitWidth::I32,
                },
                Nullability::Nullable,
            ),
            column(
                "amount",
                SqlType::Decimal {
                    precision: Some(10),
                    scale: Some(2),
                },
                Nullability::Nullable,
            ),
            column(
                "status",
                SqlType::String { max_length: None },
                Nullability::Nullable,
            ),
        ])),
    );
    catalog.insert(
        "customers".to_string(),
        Arc::new(RelSchema::new(vec![
            column(
                "id",
                SqlType::Integer {
                    bits: IntBitWidth::I32,
                },
                Nullability::NotNull,
            ),
            column(
                "name",
                SqlType::String { max_length: None },
                Nullability::Nullable,
            ),
        ])),
    );
    catalog
}

fn plan_with_catalog(sql: &str, catalog: &SchemaCatalog) -> PlannerResult<LogicalPlan> {
    let registry = FunctionRegistry::new();
    let provider = SqlProvider::new(catalog, &registry);
    let dialect = DuckDbDialect {};
    let mut statements = Parser::parse_sql(&dialect, sql)
        .map_err(|e| PlannerError::PlanningError(format!("Parse error: {e}")))?;
    if statements.len() != 1 {
        return Err(PlannerError::PlanningError(format!(
            "Expected one statement, found {}",
            statements.len()
        )));
    }
    plan_statement(statements.remove(0), &provider)
}

fn plan_sql(sql: &str) -> PlannerResult<LogicalPlan> {
    plan_with_catalog(sql, &make_catalog())
}

#[test]
fn simple_select() {
    let plan = plan_sql("SELECT id, amount FROM orders").unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
}

#[test]
fn select_star() {
    let plan = plan_sql("SELECT * FROM orders").unwrap();
    assert_eq!(plan.schema().fields().len(), 4);
}

#[test]
fn join() {
    let plan =
        plan_sql("SELECT o.id, c.name FROM orders o JOIN customers c ON o.customer_id = c.id")
            .unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
}

#[test]
fn group_by() {
    let plan = plan_sql("SELECT status, SUM(amount) AS total FROM orders GROUP BY status").unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
}

#[test]
fn unknown_table_error() {
    assert!(plan_sql("SELECT * FROM nonexistent").is_err());
}

#[test]
fn union() {
    let plan = plan_sql(
        "SELECT id, status FROM orders UNION ALL SELECT id, name AS status FROM customers",
    )
    .unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
}

#[test]
fn aggregate_with_having() {
    let plan =
        plan_sql("SELECT status, COUNT(*) AS cnt FROM orders GROUP BY status HAVING COUNT(*) > 1")
            .unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
}

#[test]
fn subquery_in_where() {
    let plan =
        plan_sql("SELECT id FROM orders WHERE customer_id IN (SELECT id FROM customers)").unwrap();
    assert_eq!(plan.schema().fields().len(), 1);
}

#[test]
fn left_join_makes_right_side_nullable() {
    let plan =
        plan_sql("SELECT o.id, c.name FROM orders o LEFT JOIN customers c ON o.customer_id = c.id")
            .unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
    assert!(plan.schema().fields()[1].is_nullable());
}

#[test]
fn order_by_limit() {
    let plan = plan_sql("SELECT id, amount FROM orders ORDER BY amount DESC LIMIT 10").unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
}

#[test]
fn case_expression() {
    let plan =
        plan_sql("SELECT CASE WHEN status = 'shipped' THEN 1 ELSE 0 END AS is_shipped FROM orders")
            .unwrap();
    assert_eq!(plan.schema().fields().len(), 1);
    assert_eq!(plan.schema().fields()[0].name(), "is_shipped");
}

#[test]
fn empty_sql_error() {
    assert!(plan_sql("").is_err());
}

fn make_store_qualified_catalog() -> SchemaCatalog {
    let mut catalog: SchemaCatalog = HashMap::new();
    catalog.insert(
        "lake.main.golden_records".to_string(),
        Arc::new(RelSchema::new(vec![
            column(
                "entity_id",
                SqlType::String { max_length: None },
                Nullability::NotNull,
            ),
            column(
                "given_name",
                SqlType::String { max_length: None },
                Nullability::Nullable,
            ),
        ])),
    );
    catalog
}

#[test]
fn store_qualified_table_resolution() {
    let plan = plan_with_catalog(
        "SELECT entity_id, given_name FROM lake.main.golden_records",
        &make_store_qualified_catalog(),
    )
    .unwrap();
    assert_eq!(plan.schema().fields().len(), 2);
}

#[test]
fn bare_name_still_resolves() {
    let plan = plan_sql("SELECT id FROM orders").unwrap();
    assert_eq!(plan.schema().fields().len(), 1);
}

#[test]
fn plans_pre_parsed_ast() {
    let catalog = make_store_qualified_catalog();
    let registry = FunctionRegistry::new();
    let provider = SqlProvider::new(&catalog, &registry);
    let dialect = DuckDbDialect {};
    let mut statements =
        Parser::parse_sql(&dialect, "SELECT entity_id FROM lake.main.golden_records").unwrap();
    let plan = plan_statement(statements.remove(0), &provider).unwrap();
    assert_eq!(plan.schema().fields().len(), 1);
}
