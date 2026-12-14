//! Conservative, read-only index suggestions from declared PostgreSQL statements.
//!
//! A candidate is a review aid, never an instruction to mutate a database or an
//! entity file. Only plain, single-relation predicates with provable column
//! provenance contribute; everything ambiguous is an explicit abstention.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::ControlFlow;
use std::path::PathBuf;

use er_entity_spec::{Catalog, Entity, Store};
use serde::Serialize;

use crate::rewrite::rewrite_control_parser;
use crate::sqlparser::ast::{
    BinaryOperator, Expr, ObjectName, OrderByKind, Select, SetExpr, Statement, TableFactor,
    visit_expressions,
};
use crate::sqlparser::dialect::PostgreSqlDialect;
use crate::sqlparser::parser::Parser;
use crate::statement::LoadedStatement;

/// One suggested ordered index declaration and every statement supporting it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndexCandidate {
    /// The store-qualified relation, such as `public.jobs`.
    pub relation: String,
    /// The suggested index columns, in order.
    pub columns: Vec<String>,
    /// Every source statement that independently supports this candidate.
    pub sources: Vec<PathBuf>,
    /// Why those statements support it. This is not a performance claim.
    pub rationale: String,
}

/// A statement for which the advisor cannot safely derive a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndexAbstention {
    /// The statement that could not be analysed safely.
    pub source: PathBuf,
    /// The structural reason for abstaining.
    pub reason: String,
}

/// The complete, deterministic advisor report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct IndexAdviceReport {
    /// Candidates not already covered by an existing declaration.
    pub candidates: Vec<IndexCandidate>,
    /// Explicitly unsupported or ambiguous statements.
    pub abstentions: Vec<IndexAbstention>,
}

#[derive(Default)]
struct Draft {
    columns: Vec<String>,
    roles: BTreeMap<String, ColumnRole>,
    reasons: BTreeSet<String>,
    sources: BTreeSet<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ColumnRole {
    Equality,
    Range,
    Order,
}

/// Derive index candidates from a loaded catalog and its declared statements.
#[must_use]
pub fn index_advice(catalog: &Catalog, statements: &[LoadedStatement]) -> IndexAdviceReport {
    let mut drafts: BTreeMap<(String, Vec<String>), Draft> = BTreeMap::new();
    let mut abstentions = Vec::new();
    for statement in statements {
        let Some(entity) = catalog
            .entities()
            .iter()
            .find(|entity| entity.name == statement.entity)
        else {
            abstain(&mut abstentions, statement, "unknown owning entity");
            continue;
        };
        if !entity.generate.stores.contains(&Store::Postgres) {
            continue;
        }
        match candidate_from_statement(entity, statement) {
            Ok(Some(draft)) => {
                if covered(entity, &draft.columns) {
                    continue;
                }
                let key = (format!("public.{}", entity.relation), draft.columns.clone());
                let merged = drafts.entry(key).or_default();
                for column in draft.columns {
                    if !merged.columns.contains(&column) {
                        merged.columns.push(column);
                    }
                }
                merged.reasons.extend(draft.reasons);
                merged.sources.extend(draft.sources);
            }
            Ok(None) => {}
            Err(reason) => abstain(&mut abstentions, statement, reason),
        }
    }

    let candidates = drafts
        .into_iter()
        .map(|((relation, columns), draft)| IndexCandidate {
            relation,
            columns,
            sources: draft.sources.into_iter().collect(),
            rationale: format!(
                "{}; review only: benchmark this candidate with representative EXPLAIN (ANALYZE, BUFFERS) evidence before accepting it",
                draft.reasons.into_iter().collect::<Vec<_>>().join("; ")
            ),
        })
        .collect();
    abstentions.sort_by(|left, right| {
        left.source
            .cmp(&right.source)
            .then(left.reason.cmp(&right.reason))
    });
    IndexAdviceReport {
        candidates,
        abstentions,
    }
}

/// Render a report as a stable, human-readable review checklist.
#[must_use]
pub fn render_index_advice(report: &IndexAdviceReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} candidate(s)", report.candidates.len());
    for candidate in &report.candidates {
        let _ = writeln!(
            out,
            "\n{} ({})\n  {}",
            candidate.relation,
            candidate.columns.join(", "),
            candidate.rationale
        );
        for source in &candidate.sources {
            let _ = writeln!(out, "  source: {}", source.display());
        }
    }
    let _ = writeln!(out, "\n{} abstention(s)", report.abstentions.len());
    for abstention in &report.abstentions {
        let _ = writeln!(
            out,
            "  {}: {}",
            abstention.source.display(),
            abstention.reason
        );
    }
    out
}

/// Render the report as pretty JSON for review automation.
#[must_use]
pub fn render_index_advice_json(report: &IndexAdviceReport) -> String {
    serde_json::to_string_pretty(report).expect("index advice contains only JSON-safe values")
}

fn abstain(out: &mut Vec<IndexAbstention>, statement: &LoadedStatement, reason: impl Into<String>) {
    out.push(IndexAbstention {
        source: statement.path.clone(),
        reason: reason.into(),
    });
}

fn candidate_from_statement(
    entity: &Entity,
    statement: &LoadedStatement,
) -> Result<Option<Draft>, String> {
    let parsed = Parser::parse_sql(
        &PostgreSqlDialect {},
        &rewrite_control_parser(&statement.sql),
    )
    .map_err(|error| format!("unparseable statement: {error}"))?;
    let [parsed] = parsed.as_slice() else {
        return Err("expected exactly one statement".into());
    };
    let Statement::Query(query) = parsed else {
        return Ok(None);
    };
    let select = match query.body.as_ref() {
        SetExpr::Select(select) => Some(select.as_ref()),
        _ => None,
    };
    let Some(select) = select else {
        return Err("only a plain SELECT has unambiguous index provenance".into());
    };
    let (alias, selection) = relation_alias(entity, select)?;
    let mut draft = Draft::default();
    if let Some(predicate) = selection {
        if contains_or(predicate) {
            return Err("OR branches have unclear index selectivity".into());
        }
        let mut predicates = Vec::new();
        collect_conjuncts(predicate, &mut predicates);
        for predicate in predicates {
            collect_predicate(entity, &alias, predicate, &mut draft)?;
        }
    }
    collect_order_by(entity, &alias, query, &mut draft)?;
    if draft.columns.is_empty() {
        return Ok(None);
    }
    draft.columns.sort_by_key(|column| draft.roles[column]);
    draft.sources.insert(statement.path.clone());
    Ok(Some(draft))
}

fn relation_alias<'a>(
    entity: &Entity,
    select: &'a Select,
) -> Result<(String, Option<&'a Expr>), String> {
    if select.from.len() != 1 || !select.from[0].joins.is_empty() {
        return Err("joins and multiple FROM items have unresolved provenance".into());
    }
    let TableFactor::Table { name, alias, .. } = &select.from[0].relation else {
        return Err("derived or function relations have unresolved provenance".into());
    };
    let parts = normalized_object_name(name);
    if parts.last().map(String::as_str) != Some(entity.relation.as_str())
        || parts
            .iter()
            .rev()
            .nth(1)
            .is_some_and(|part| part != "public")
    {
        return Err("the FROM relation does not match the owning entity".into());
    }
    let alias = alias.as_ref().map_or_else(
        || entity.relation.clone(),
        |alias| normalize_identifier(&alias.name),
    );
    Ok((alias, select.selection.as_ref()))
}

fn normalized_object_name(name: &ObjectName) -> Vec<String> {
    name.0
        .iter()
        .map(|part| {
            part.as_ident()
                .map_or_else(|| part.to_string(), normalize_identifier)
        })
        .collect()
}

fn normalize_identifier(identifier: &crate::sqlparser::ast::Ident) -> String {
    if identifier.quote_style.is_some() {
        identifier.value.clone()
    } else {
        identifier.value.to_lowercase()
    }
}

fn contains_or(expression: &Expr) -> bool {
    let mut found = false;
    let _ = visit_expressions(expression, |expr| {
        if matches!(
            expr,
            Expr::BinaryOp {
                op: BinaryOperator::Or,
                ..
            }
        ) {
            found = true;
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    found
}

fn collect_conjuncts<'a>(expression: &'a Expr, out: &mut Vec<&'a Expr>) {
    match expression {
        Expr::BinaryOp {
            left,
            op: BinaryOperator::And,
            right,
        } => {
            collect_conjuncts(left, out);
            collect_conjuncts(right, out);
        }
        Expr::Nested(inner) => collect_conjuncts(inner, out),
        _ => out.push(expression),
    }
}

fn collect_predicate(
    entity: &Entity,
    alias: &str,
    predicate: &Expr,
    draft: &mut Draft,
) -> Result<(), String> {
    match predicate {
        Expr::BinaryOp { left, op, right } => {
            let kind = match op {
                BinaryOperator::Eq => Some((ColumnRole::Equality, "equality")),
                BinaryOperator::Gt
                | BinaryOperator::GtEq
                | BinaryOperator::Lt
                | BinaryOperator::LtEq => Some((ColumnRole::Range, "range")),
                _ => None,
            };
            if let Some((role, label)) = kind {
                if let Some(column) = plain_column(entity, alias, left)
                    && is_value(right)
                {
                    push_column(draft, &column, role, label);
                    return Ok(());
                }
                if let Some(column) = plain_column(entity, alias, right)
                    && is_value(left)
                {
                    push_column(draft, &column, role, label);
                    return Ok(());
                }
            }
        }
        Expr::Like { pattern, .. } | Expr::ILike { pattern, .. } => {
            let leading = matches!(
                pattern.as_ref(),
                Expr::Value(value)
                    if matches!(&value.value, crate::sqlparser::ast::Value::SingleQuotedString(value)
                        if value.starts_with('%') || value.starts_with('_'))
            );
            return Err(if leading {
                "leading-wildcard pattern matching has no ordinary B-tree candidate".into()
            } else {
                "pattern matching requires a separately measured operator-class decision".into()
            });
        }
        _ => {}
    }
    if references_known_column(entity, alias, predicate) {
        return Err(
            "computed, wrapped, or non-comparison predicates have unclear index semantics".into(),
        );
    }
    Ok(())
}

fn push_column(draft: &mut Draft, column: &str, role: ColumnRole, label: &str) {
    if role == ColumnRole::Range
        && draft
            .roles
            .iter()
            .any(|(present, role)| *role == ColumnRole::Range && present != column)
    {
        return;
    }
    if !draft.columns.iter().any(|present| present == column) {
        draft.columns.push(column.to_string());
    }
    draft
        .roles
        .entry(column.to_string())
        .and_modify(|present| *present = (*present).min(role))
        .or_insert(role);
    draft
        .reasons
        .insert(format!("{label} predicate on {column}"));
}

fn plain_column(entity: &Entity, alias: &str, expression: &Expr) -> Option<String> {
    let parts = match expression {
        Expr::Identifier(identifier) => vec![normalize_identifier(identifier)],
        Expr::CompoundIdentifier(identifiers) => {
            identifiers.iter().map(normalize_identifier).collect()
        }
        _ => return None,
    };
    let name = parts.last()?.clone();
    if !entity.columns.iter().any(|column| column.name == name) {
        return None;
    }
    if parts.len() > 1
        && parts[..parts.len() - 1]
            .last()
            .is_some_and(|part| part != alias)
    {
        return None;
    }
    Some(name)
}

fn is_value(expression: &Expr) -> bool {
    let mut references_column = false;
    let _ = visit_expressions(expression, |expr| {
        if matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            references_column = true;
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    !references_column
}

fn references_known_column(entity: &Entity, alias: &str, expression: &Expr) -> bool {
    let mut found = false;
    let _ = visit_expressions(expression, |expr| {
        if plain_column(entity, alias, expr).is_some() {
            found = true;
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    found
}

fn collect_order_by(
    entity: &Entity,
    alias: &str,
    query: &crate::sqlparser::ast::Query,
    draft: &mut Draft,
) -> Result<(), String> {
    let Some(order_by) = &query.order_by else {
        return Ok(());
    };
    if order_by.interpolate.is_some() {
        return Err("INTERPOLATE is outside B-tree ordering advice".into());
    }
    let OrderByKind::Expressions(expressions) = &order_by.kind else {
        return Err("ORDER BY ALL is not a declared column sequence".into());
    };
    let mut direction = None;
    for expression in expressions {
        if expression.options.nulls_first.is_some() {
            return Err(
                "explicit NULLS ordering needs a matching measured index definition".into(),
            );
        }
        let ascending = expression.options.asc.unwrap_or(true);
        if direction.is_some_and(|present| present != ascending) {
            return Err(
                "mixed ORDER BY directions need a matching measured index definition".into(),
            );
        }
        direction = Some(ascending);
        let Some(column) = plain_column(entity, alias, &expression.expr) else {
            return Err(
                "computed or unresolved ORDER BY expressions are not index candidates".into(),
            );
        };
        push_column(draft, &column, ColumnRole::Order, "ORDER BY");
    }
    Ok(())
}

fn covered(entity: &Entity, columns: &[String]) -> bool {
    let declared = entity
        .indexes
        .iter()
        .filter(|index| index.r#where.is_none())
        .map(|index| index.columns.clone())
        .chain([entity.key.clone(), entity.natural_key.clone()]);
    declared
        .into_iter()
        .any(|existing| existing.len() >= columns.len() && existing[..columns.len()] == *columns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statement::{Mode, Operation, Pin, Returns};

    fn catalog(indexes: &[(&str, &[&str])]) -> Catalog {
        catalog_with(indexes, false)
    }

    fn catalog_with(indexes: &[(&str, &[&str])], partial: bool) -> Catalog {
        let mut entity: Entity = serde_norway::from_str(
            r#"
kind: entity
version: 1
name: widget
relation: widgets
description: "Advisor fixture"
key: [id]
generate:
  stores: [postgres]
  languages: [rust]
  wire: []
columns:
  - { name: id, type: varchar, nullable: false, description: "Primary key" }
  - { name: org_id, type: varchar, description: "Owning org" }
  - { name: state, type: varchar, description: "Lifecycle state" }
  - { name: created_at, type: timestamp, nullable: false, description: "Creation time" }
  - { name: updated_at, type: timestamp, nullable: false, description: "Update time" }
  - { name: email, type: varchar, description: "Contact field" }
"#,
        )
        .unwrap();
        entity.indexes = indexes
            .iter()
            .map(|(name, columns)| er_entity_spec::Index {
                name: (*name).into(),
                columns: columns.iter().map(|column| (*column).into()).collect(),
                unique: false,
                r#where: partial.then(|| "state = 'active'".into()),
            })
            .collect();
        Catalog::from_entities(vec![entity]).unwrap()
    }

    fn statement(name: &str, sql: &str) -> LoadedStatement {
        LoadedStatement {
            entity: "widget".into(),
            operation: Operation::Read,
            description: "Advisor fixture statement".into(),
            params: vec![],
            returns: Returns::None,
            mode: Mode::Full,
            reads: vec![],
            pin: Pin::Snapshot,
            pin_reason: String::new(),
            scope: None,
            scope_reason: String::new(),
            sql: sql.into(),
            path: PathBuf::from(format!("entities/widget/read/{name}.sql")),
        }
    }

    fn advise(indexes: &[(&str, &[&str])], statements: &[LoadedStatement]) -> IndexAdviceReport {
        index_advice(&catalog(indexes), statements)
    }

    #[test]
    fn orders_equality_range_and_order_columns() {
        let report = advise(
            &[],
            &[statement(
                "queue",
                "SELECT id FROM public.widgets WHERE org_id = $org AND state = 'queued' \
                  AND created_at >= $after ORDER BY updated_at DESC, id DESC",
            )],
        );
        assert_eq!(report.candidates.len(), 1, "{report:#?}");
        let candidate = &report.candidates[0];
        assert_eq!(candidate.relation, "public.widgets");
        assert_eq!(
            candidate.columns,
            ["org_id", "state", "created_at", "updated_at", "id"]
        );
        assert!(candidate.rationale.contains("equality predicate on org_id"));
        assert!(
            candidate
                .rationale
                .contains("range predicate on created_at")
        );
        assert!(
            candidate
                .rationale
                .contains("ORDER BY predicate on updated_at")
        );
        assert!(candidate.rationale.contains("EXPLAIN (ANALYZE, BUFFERS)"));
    }

    #[test]
    fn equality_precedes_one_range_regardless_of_sql_order() {
        let report = advise(
            &[],
            &[statement(
                "reordered",
                "SELECT id FROM public.widgets WHERE created_at > $after \
                  AND org_id = $org AND updated_at < $before AND state = $state \
                  ORDER BY id",
            )],
        );
        assert_eq!(
            report.candidates[0].columns,
            ["org_id", "state", "created_at", "id"]
        );
        assert!(!report.candidates[0].rationale.contains("updated_at"));
    }

    #[test]
    fn existing_prefix_covers_a_candidate_but_not_a_longer_one() {
        let covered = advise(
            &[("widgets_org_state", &["org_id", "state", "created_at"])],
            &[statement(
                "covered",
                "SELECT id FROM public.widgets WHERE org_id = $org AND state = $state",
            )],
        );
        assert_eq!(covered.candidates, Vec::new());

        let longer = advise(
            &[("widgets_org_state", &["org_id", "state"])],
            &[statement(
                "longer",
                "SELECT id FROM public.widgets WHERE org_id = $org AND state = $state \
                  AND created_at > $after",
            )],
        );
        assert_eq!(
            longer.candidates[0].columns,
            ["org_id", "state", "created_at"]
        );
    }

    #[test]
    fn duplicate_candidates_merge_sources_deterministically() {
        let statements = vec![
            statement(
                "z_second",
                "SELECT id FROM public.widgets WHERE org_id = $org",
            ),
            statement(
                "a_first",
                "SELECT id FROM public.widgets WHERE org_id = $org",
            ),
        ];
        let first = advise(&[], &statements);
        let second = advise(&[], &statements);
        assert_eq!(first, second);
        assert_eq!(first.candidates.len(), 1);
        assert_eq!(first.candidates[0].sources.len(), 2);
        assert!(first.candidates[0].sources[0].ends_with("a_first.sql"));
        assert!(render_index_advice(&first).contains("source:"));
        let json: serde_json::Value =
            serde_json::from_str(&render_index_advice_json(&first)).unwrap();
        assert_eq!(json["candidates"][0]["relation"], "public.widgets");
    }

    #[test]
    fn partial_indexes_do_not_supply_general_coverage() {
        let catalog = catalog_with(&[("widgets_org_active", &["org_id"])], true);
        let report = index_advice(
            &catalog,
            &[statement(
                "partial",
                "SELECT id FROM public.widgets WHERE org_id = $org AND state = 'queued'",
            )],
        );
        assert_eq!(report.candidates.len(), 1);
    }

    #[test]
    fn ambiguous_shapes_abstain_without_candidates() {
        let cases = [
            (
                "or_branch",
                "SELECT id FROM public.widgets WHERE org_id = $org OR state = 'queued'",
                "OR branches",
            ),
            (
                "wrapped",
                "SELECT id FROM public.widgets WHERE lower(email) = $email",
                "computed, wrapped",
            ),
            (
                "wildcard",
                "SELECT id FROM public.widgets WHERE email ILIKE '%@example.com'",
                "leading-wildcard",
            ),
            (
                "join",
                "SELECT widgets.id FROM public.widgets JOIN public.other ON widgets.org_id = other.org_id",
                "joins",
            ),
            (
                "wrong_relation",
                "SELECT id FROM public.other WHERE org_id = $org",
                "FROM relation",
            ),
            (
                "mixed_direction",
                "SELECT id FROM public.widgets ORDER BY created_at, id DESC",
                "mixed ORDER BY",
            ),
            (
                "parse_failure",
                "SELECT FROM public.widgets WHERE",
                "unparseable",
            ),
        ];
        for (name, sql, expected) in cases {
            let report = advise(&[], &[statement(name, sql)]);
            assert!(report.candidates.is_empty(), "{name}: {report:#?}");
            assert_eq!(report.abstentions.len(), 1, "{name}: {report:#?}");
            assert!(
                report.abstentions[0].reason.contains(expected),
                "{name}: {report:#?}"
            );
        }
    }

    #[test]
    fn no_predicate_or_order_means_no_candidate() {
        let report = advise(&[], &[statement("all", "SELECT id FROM public.widgets")]);
        assert_eq!(report, IndexAdviceReport::default());
    }
}
