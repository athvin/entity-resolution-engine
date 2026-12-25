//! Plan an already-parsed SQL statement into a DataFusion LogicalPlan.

use datafusion_expr::LogicalPlan;
use datafusion_sql::planner::SqlToRel;

use crate::planner::datafusion_bridge::provider::SqlProvider;
use crate::planner::error::{PlannerError, PlannerResult};

/// The statement must use the sqlparser version DataFusion bundles, reachable as
/// [`datafusion_expr::sqlparser::ast::Statement`]. Parsing and dialect selection
/// happen in the caller so rewrites can run before planning.
pub(crate) fn plan_statement(
    statement: datafusion_expr::sqlparser::ast::Statement,
    provider: &SqlProvider,
) -> PlannerResult<LogicalPlan> {
    SqlToRel::new(provider)
        .sql_statement_to_plan(statement)
        .map_err(|e| PlannerError::PlanningError(e.to_string()))
}

#[cfg(test)]
#[path = "planner_test.rs"]
mod tests;
