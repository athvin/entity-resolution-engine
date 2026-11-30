//! Count each model rule before its pair table or scores are written.

use anyhow::{Context, Result, bail};
use dedupe_core::blocking::BlockingRule;
use dedupe_core::{Session, Settings};
use er_config::Config;

/// The default bounds a single rule. Ten million records sharing 18,000
/// equally populated keys generate roughly 2.8 billion pairs.
const DEFAULT_MAX_PAIRS: u64 = 100_000_000;

/// `changed` is the whole corpus for full scoring. For partial scoring the
/// engine pairs changed records with one another and unchanged records with
/// changed ones. It never compares two unchanged records in that pass.
pub(super) fn check(
    session: &Session,
    config: &Config,
    member: &str,
    settings: &Settings,
    changed: &str,
    unchanged: Option<&str>,
) -> Result<()> {
    let limit = config
        .max_candidate_pairs_per_rule
        .unwrap_or(DEFAULT_MAX_PAIRS);
    let delta_rows = super::count_rows(session, changed)? as u128;
    let kept_rows = unchanged
        .map(|table| super::count_rows(session, table))
        .transpose()?
        .unwrap_or(0) as u128;
    // Even a cartesian rule cannot hit the limit on a small input or an empty
    // delta. This also avoids inspecting irrelevant columns on those passes.
    let possible = delta_rows * delta_rows.saturating_sub(1) / 2 + delta_rows * kept_rows;
    if possible <= u128::from(limit) {
        return Ok(());
    }
    let all_pairs = BlockingRule {
        index: 0,
        sql: "1=1".into(),
        arrays_to_explode: Vec::new(),
    };
    let rules = if settings.blocking_rules.is_empty() {
        std::slice::from_ref(&all_pairs)
    } else {
        &settings.blocking_rules
    };
    for rule in rules {
        let estimate = dedupe_core::blocking_analysis::scoped_rule_pairs(
            session, settings, rule, changed, unchanged, limit,
        )
        .with_context(|| {
            format!(
                "estimate blocking rule {} for member '{member}': {}",
                rule.index, rule.sql
            )
        })?;
        let count = estimate.count;
        if count > u128::from(limit) {
            // A registered model can differ from the current config. Only use a
            // declared name when its key actually leads this model predicate.
            let name = config
                .blocking
                .iter()
                .find(|key| {
                    let predicate = er_compile::blocking_predicate(&key.expr);
                    rule.sql == predicate
                        || rule
                            .sql
                            .strip_prefix(&predicate)
                            .is_some_and(|rest| rest.starts_with(" AND "))
                })
                .map_or(rule.sql.as_str(), |key| &key.key_type);
            let qualifier = if estimate.is_lower_bound {
                "at least "
            } else {
                ""
            };
            bail!(
                "member '{member}' blocking rule '{name}' produces {qualifier}{count} candidate pairs, exceeding max_candidate_pairs_per_rule={limit}"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dedupe_core::session::SessionOptions;

    fn fixture(rule: &str, link_type: &str) -> (Session, Config, Settings) {
        let session = Session::open_in_memory(SessionOptions::deterministic()).unwrap();
        let config =
            er_config::load_config_str(include_str!("../../er-config/tests/fixtures/default.yaml"))
                .unwrap();
        let model = serde_json::json!({
            "link_type": link_type, "unique_id_column_name": "id", "comparisons": [],
            "blocking_rules_to_generate_predictions": [rule]
        });
        let settings = Settings::from_json_str(&model.to_string()).unwrap();
        (session, config, settings)
    }

    #[test]
    fn compound_rule_refuses_billions_of_pairs_from_a_small_group_census() {
        let sql = er_compile::blocking_predicate("substr(family_name,1,4) || '|' || addr_postal");
        let (session, config, settings) = fixture(&sql, "dedupe_only");
        session.execute_batch("CREATE VIEW records AS SELECT i AS id, 'Smith' AS family_name, '01234' AS addr_postal FROM range(1000000) t(i)").unwrap();
        let err = check(&session, &config, "people", &settings, "records", None)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("'name_postal' produces 499999500000 candidate pairs"),
            "{err}"
        );
    }

    #[test]
    fn incremental_counts_cross_and_changed_pairs_with_link_only_within_sources() {
        let (session, mut config, settings) = fixture("l.email = r.email", "link_only");
        session.execute_batch("CREATE TABLE changed(id INT, source_dataset TEXT, email TEXT);
            INSERT INTO changed VALUES (1,'a','x'),(2,'a','x'),(3,'b','x'),(4,'a',NULL);
            CREATE TABLE kept AS SELECT i AS id,'a' AS source_dataset,'x' AS email FROM range(10,20) t(i)").unwrap();
        // 30 cross pairs, including same-source cross pairs as predict_between
        // does, plus two different-source pairs within the changed records.
        config.max_candidate_pairs_per_rule = Some(32);
        check(&session, &config, "m", &settings, "changed", Some("kept")).unwrap();
        config.max_candidate_pairs_per_rule = Some(31);
        let err = check(&session, &config, "m", &settings, "changed", Some("kept"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("32 candidate pairs"), "{err}");
    }

    #[test]
    fn residual_predicate_uses_actual_candidates_including_the_exact_limit() {
        let (session, mut config, settings) = fixture("l.a = r.a OR l.b = r.b", "dedupe_only");
        session.execute_batch("CREATE TABLE changed(id INT, a INT, b INT); INSERT INTO changed VALUES (1,1,1),(2,1,2),(3,3,2),(4,NULL,NULL)").unwrap();
        config.max_candidate_pairs_per_rule = Some(2);
        check(&session, &config, "m", &settings, "changed", None).unwrap();
        config.max_candidate_pairs_per_rule = Some(1);
        let err = check(&session, &config, "m", &settings, "changed", None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("at least 2 candidate pairs"), "{err}");
    }
}
