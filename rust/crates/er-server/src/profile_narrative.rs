//! The profile narrative's input (#1718): a stored profile reduced to what a
//! model may see.
//!
//! Ported from the web app's `narratable`. It is an allowlist, never a
//! delete-list: every field built here is a count, a rate, a length or a
//! derived statistic. The profile's value-bearing fields (`top_values`'s
//! values, `lex_min`/`lex_max`, `num_min`/`num_max`) are never read — the one
//! thing taken from `top_values` is the leading entry's SHARE — and the
//! profile is read with values redacted besides, so a new column on
//! `column_profile` cannot reach the prompt by being forgotten here.
//!
//! Findings travel with their prose. Exactly one rule interpolates a raw value
//! into its message (P004, placeholders) and it draws from a fixed list of
//! absence markers, a property `er-profile`'s own
//! `a_finding_message_names_placeholders_and_never_real_values` enforces.

use er_ai::narrate::{
    MAX_COLUMNS, MAX_KEYS, NarratableColumn, NarratableFinding, NarratableKey, NarratableProfile,
    round,
};
use serde_json::Value;

use crate::read::ProfileReport;

/// The metering purpose of a narrative.
pub const PURPOSE: &str = "profile_narrative";

fn number(column: &Value, field: &str) -> Option<f64> {
    column.get(field).and_then(Value::as_f64)
}

/// The best-fitting type and its pass rate, as the web app's `inferredType`.
fn inferred_type(column: &Value) -> (String, Option<f64>) {
    let non_null = number(column, "non_null_count").unwrap_or(0.0);
    if non_null == 0.0 {
        return ("empty".to_string(), None);
    }
    let mut best: Option<(&str, f64)> = None;
    for (label, field) in [
        ("boolean", "cast_boolean"),
        ("integer", "cast_bigint"),
        ("number", "cast_double"),
        ("date", "cast_date"),
        ("timestamp", "cast_timestamp"),
    ] {
        let passes = number(column, field).unwrap_or(0.0);
        // Strictly greater, so the first of equals wins, as in the original.
        if best.is_none_or(|(_, top)| passes > top) {
            best = Some((label, passes));
        }
    }
    match best {
        Some((label, passes)) if passes > 0.0 => {
            (label.to_string(), Some(round(passes / non_null, 2)))
        }
        _ => ("text".to_string(), None),
    }
}

fn narratable_column(column: &Value) -> NarratableColumn {
    let rows = number(column, "row_count").unwrap_or(0.0);
    let non_null = number(column, "non_null_count").unwrap_or(0.0);
    let blank = number(column, "blank_count").unwrap_or(0.0);
    let exact = number(column, "distinct_exact");
    let distinct = exact
        .or_else(|| number(column, "distinct_approx"))
        .unwrap_or(0.0);
    let (looks_like, type_conformance) = inferred_type(column);
    NarratableColumn {
        name: column
            .get("column_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        fill_rate: if rows == 0.0 {
            0.0
        } else {
            round((non_null - blank) / rows, 2)
        },
        blank_rate: if rows == 0.0 {
            0.0
        } else {
            round(blank / rows, 2)
        },
        cardinality_ratio: if non_null == 0.0 {
            0.0
        } else {
            round(distinct / non_null, 2)
        },
        // Only the EXACT count can answer this; the sketch is wrong in both
        // directions, so a verdict from it would be a guess.
        unique: exact.map(|n| (n - non_null).abs() < f64::EPSILON),
        len_p50: number(column, "len_p50"),
        len_p95: number(column, "len_p95"),
        looks_like,
        type_conformance,
        entropy_bits: number(column, "entropy_bits").map(|bits| round(bits, 2)),
        top_share: column
            .get("top_values")
            .and_then(Value::as_array)
            .and_then(|values| values.first())
            .and_then(|first| first.get("share"))
            .and_then(Value::as_f64),
    }
}

/// Reduce a stored profile to what may be sent to a model.
#[must_use]
pub fn narratable(report: &ProfileReport) -> NarratableProfile {
    NarratableProfile {
        subject: report.subject.clone(),
        row_count: report.row_count,
        column_count: report.column_count,
        sampled: report.sampled,
        columns: report
            .columns
            .iter()
            .take(MAX_COLUMNS)
            .map(narratable_column)
            .collect(),
        findings: report
            .findings
            .iter()
            .map(|finding| NarratableFinding {
                code: finding.code.clone(),
                severity: finding.severity.clone(),
                column: finding.column_name.clone(),
                message: finding.message.clone(),
            })
            .collect(),
        blocking: report
            .candidate_keys
            .iter()
            .take(MAX_KEYS)
            .map(|key| {
                let rows = key.row_count as f64;
                let total = rows * (rows - 1.0) / 2.0;
                let expected = key.expected_pairs as f64;
                NarratableKey {
                    key: key.key_columns.join(" + "),
                    expected_pairs: expected,
                    eliminated: if total == 0.0 {
                        0.0
                    } else {
                        round(1.0 - expected / total, 4)
                    },
                    unreachable: round(key.pair_loss_from_nulls, 4),
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(columns: Vec<Value>) -> ProfileReport {
        ProfileReport {
            profiled: true,
            profile_run_id: "run-1".to_string(),
            subject: "raw".to_string(),
            source_system: "crm".to_string(),
            tier: 2,
            data_snapshot: 7,
            corpus_digest: "d".to_string(),
            row_count: 800,
            column_count: 2,
            ingest_batch_id: None,
            config_hash: None,
            model_version: None,
            sampled: false,
            sample_proportion: None,
            sample_seed: None,
            duration_ms: 10,
            captured_at: chrono::Utc::now(),
            columns,
            findings: vec![crate::read::ProfileFinding {
                code: "P004".to_string(),
                severity: "warn".to_string(),
                column_name: Some("email".to_string()),
                message: "email holds placeholders such as n/a".to_string(),
                detail: Some(json!({ "examples": ["leak@example.com"] })),
                blocking: false,
            }],
            candidate_keys: vec![crate::read::CandidateKeyItem {
                key_columns: vec!["postcode".to_string(), "family_name".to_string()],
                row_count: 800,
                covered_rows: 790,
                distinct_values: 600,
                expected_pairs: 3_196,
                largest_block_pairs: 10,
                largest_block_rows: 5,
                entropy_bits: 9.0,
                pair_loss_from_nulls: 0.012_34,
            }],
        }
    }

    fn email() -> Value {
        json!({
            "column_name": "email", "row_count": 800, "non_null_count": 790, "blank_count": 10,
            "distinct_approx": 770, "distinct_exact": 780, "len_p50": 21, "len_p95": 34,
            "cast_bigint": 0, "cast_double": 0, "cast_date": 0, "cast_timestamp": 0, "cast_boolean": 0,
            "entropy_bits": 9.6123,
            "top_values": [{ "value": "ada@example.com", "count": 4, "share": 0.005 }],
            "lex_min": "aaron@example.com", "lex_max": "zoe@example.com",
            "num_min": null, "num_max": null,
        })
    }

    #[test]
    fn a_profile_reduces_to_statistics_and_never_a_value() {
        let built = narratable(&report(vec![email()]));
        let column = &built.columns[0];
        assert_eq!(column.fill_rate, 0.98);
        assert_eq!(column.blank_rate, 0.01);
        assert_eq!(column.cardinality_ratio, 0.99);
        assert_eq!(column.unique, Some(false));
        assert_eq!(column.looks_like, "text");
        assert_eq!(column.entropy_bits, Some(9.61));
        assert_eq!(column.top_share, Some(0.005));
        assert_eq!(built.blocking[0].key, "postcode + family_name");
        assert_eq!(built.blocking[0].eliminated, 0.99);
        assert_eq!(built.blocking[0].unreachable, 0.0123);

        let sent = er_ai::narrate::user_content(&built);
        for value in [
            "ada@example.com",
            "aaron@example.com",
            "zoe@example.com",
            "leak@example.com",
            "top_values",
            "lex_min",
            "num_max",
        ] {
            assert!(!sent.contains(value), "{value} reached the prompt: {sent}");
        }
    }

    #[test]
    fn uniqueness_needs_the_exact_count_and_types_pick_the_best_cast() {
        let mut sketched = email();
        sketched["distinct_exact"] = Value::Null;
        assert_eq!(narratable(&report(vec![sketched])).columns[0].unique, None);

        let mut numeric = email();
        numeric["cast_bigint"] = json!(700);
        numeric["cast_double"] = json!(790);
        let column = &narratable(&report(vec![numeric])).columns[0];
        assert_eq!(
            (column.looks_like.as_str(), column.type_conformance),
            ("number", Some(1.0))
        );

        let empty = json!({ "column_name": "x", "row_count": 0, "non_null_count": 0, "blank_count": 0, "distinct_approx": 0 });
        let column = &narratable(&report(vec![empty])).columns[0];
        assert_eq!(
            (column.looks_like.as_str(), column.fill_rate),
            ("empty", 0.0)
        );
    }

    #[test]
    fn the_prompt_is_bounded_to_sixty_columns_and_eight_keys() {
        let mut many = report((0..75).map(|_| email()).collect());
        many.candidate_keys = (0..12).map(|_| many.candidate_keys[0].clone()).collect();
        let built = narratable(&many);
        assert_eq!(
            (built.columns.len(), built.blocking.len()),
            (MAX_COLUMNS, MAX_KEYS)
        );
    }
}
