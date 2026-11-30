//! Count model candidates for full and incremental scoring before blocking.
use crate::blocking::BlockingRule;
use crate::settings::json::LinkType;
use crate::sql::columns::symmetric_block_keys;
use crate::stages::{block, concat, hierarchy, uid_expr_for};
use crate::{DedupeError, Result, Session, Settings};

pub struct ScopedRuleCount {
    pub count: u128,
    pub is_lower_bound: bool,
}

/// Count within the changed records and across unchanged × changed. An
/// equivalence rule needs only block sizes. For other model predicates the
/// counter can stop once it has observed more than the requested limit.
///
/// # Errors
/// Propagates a rule or input error from DuckDB.
pub fn scoped_rule_pairs(
    session: &Session,
    settings: &Settings,
    rule: &BlockingRule,
    changed: &str,
    unchanged: Option<&str>,
    limit: u64,
) -> Result<ScopedRuleCount> {
    let keys = symmetric_block_keys(&rule.sql).filter(|_| !rule.is_exploding());
    let bounded = keys.is_none() && limit < i64::MAX as u64;
    let sql = if let Some(keys) = keys {
        grouped_count(&keys, settings, changed, unchanged)
    } else {
        predicate_count(rule, settings, changed, unchanged, limit)?
    };
    let value: String = session.connection().query_row(&sql, [], |row| row.get(0))?;
    let count = value.parse::<u128>().map_err(|error| {
        DedupeError::settings(format!("invalid candidate count {value}: {error}"))
    })?;
    Ok(ScopedRuleCount {
        count,
        is_lower_bound: bounded && count > u128::from(limit),
    })
}

fn grouped_count(
    keys: &[String],
    settings: &Settings,
    changed: &str,
    unchanged: Option<&str>,
) -> String {
    let names: Vec<_> = (0..keys.len()).map(|i| format!("k{i}")).collect();
    let projection = keys
        .iter()
        .zip(&names)
        .map(|(key, name)| format!("({key}) AS {name}"))
        .collect::<Vec<_>>()
        .join(", ");
    let valid = names
        .iter()
        .map(|key| format!("{key} IS NOT NULL"))
        .collect::<Vec<_>>()
        .join(" AND ");
    let by = names.join(", ");
    let link_only = settings.link_type == LinkType::LinkOnly;
    let source = if link_only {
        format!(
            ", \"{}\" AS src",
            settings.source_dataset_column.replace('"', "\"\"")
        )
    } else {
        String::new()
    };
    let records = format!("SELECT {projection}{source}, true AS changed FROM {changed}");
    let records = match unchanged {
        Some(kept) => {
            format!("{records} UNION ALL SELECT {projection}{source}, false AS changed FROM {kept}")
        }
        None => records,
    };
    // In link-only mode the within-delta arm excludes same-source pairs. The
    // cross arm in predict_between admits every match on its two disjoint inputs.
    let sql = if link_only {
        format!(
            "WITH inputs AS ({records}), counts AS (
            SELECT {by}, src, count(*) FILTER (WHERE changed)::HUGEINT AS d,
                   count(*) FILTER (WHERE NOT changed)::HUGEINT AS k
            FROM inputs WHERE {valid} GROUP BY {by}, src
        ), blocks AS (
            SELECT {by}, sum(d) AS d, sum(k) AS k,
                   coalesce(sum(d) FILTER (WHERE src IS NOT NULL), 0) AS eligible,
                   coalesce(sum(d*(d-1)//2) FILTER (WHERE src IS NOT NULL), 0) AS same_source
            FROM counts GROUP BY {by}
        ) SELECT coalesce(sum(d*k + eligible*(eligible-1)//2 - same_source), 0) FROM blocks"
        )
    } else {
        format!(
            "WITH inputs AS ({records}), blocks AS (
            SELECT {by}, count(*) FILTER (WHERE changed)::HUGEINT AS d,
                   count(*) FILTER (WHERE NOT changed)::HUGEINT AS k
            FROM inputs WHERE {valid} GROUP BY {by}
        ) SELECT coalesce(sum(d*k + d*(d-1)//2), 0) FROM blocks"
        )
    };
    format!("SELECT CAST(pair_count AS VARCHAR) FROM ({sql}) result(pair_count)")
}

/// Non-equivalence keys (for example, cross-field OR) have no disjoint blocks.
/// Count a bounded stream from the engine's own rule SQL, without scoring or
/// writing candidate tables. Reuse the UNNEST and hierarchy semantics too.
fn predicate_count(
    rule: &BlockingRule,
    settings: &Settings,
    changed: &str,
    unchanged: Option<&str>,
    limit: u64,
) -> Result<String> {
    let uid = uid_expr_for(settings);
    let rules = std::slice::from_ref(rule);
    let within = if rule.is_exploding() {
        let source = settings
            .source_dataset_required()
            .then_some(settings.source_dataset_column.as_str());
        let retained =
            block::blocking_retain_columns(&[], rule, &settings.unique_id_column, source)?;
        let exploded = block::explode_arrays_sql(changed, &rule.arrays_to_explode, &retained);
        let marginal = block::marginal_exploded_id_pairs_sql(
            rule,
            &[],
            &uid,
            settings.link_type,
            &settings.source_dataset_column,
            "exploded",
            None,
        );
        format!("WITH exploded AS ({exploded}) {marginal}")
    } else {
        block::blocked_id_pairs_sql(
            rules,
            &uid,
            settings.link_type,
            &settings.source_dataset_column,
            changed,
            &[],
            None,
        )
    };
    let with_hierarchy = |query: String, input: String| -> String {
        if let Some(h) = &settings.json.hierarchy {
            format!(
                "WITH {} AS ({input}), {} AS ({}) SELECT 1 FROM ({query}) pairs",
                concat::DF_CONCAT,
                hierarchy::DF_HIERARCHY_ANCESTORS,
                hierarchy::ancestors_sql(h)
            )
        } else {
            format!("SELECT 1 FROM ({query}) pairs")
        }
    };
    let mut parts = vec![with_hierarchy(within, format!("SELECT * FROM {changed}"))];
    if let Some(kept) = unchanged {
        let cross = block::blocked_id_pairs_cross_sql(rules, &uid, kept, changed);
        parts.push(with_hierarchy(
            cross,
            format!("SELECT * FROM {kept} UNION ALL SELECT * FROM {changed}"),
        ));
    }
    let selects = parts
        .iter()
        .map(|part| format!("({part})"))
        .collect::<Vec<_>>()
        .join(" UNION ALL ");
    // DuckDB LIMIT is a signed BIGINT. For a larger cap, count the whole stream.
    let cap = if limit < i64::MAX as u64 {
        format!(" LIMIT {}", limit + 1)
    } else {
        String::new()
    };
    Ok(format!(
        "SELECT count(*)::VARCHAR FROM (SELECT * FROM ({selects}) candidates{cap}) bounded"
    ))
}
