//! #1429: resolve standardizes its one probe record with the staged rendering
//! of the corpus's own normalizers, each repeated value computed once. These
//! tests hold the two renderings to the same rows over every edge case the
//! normalizers' goldens carry, and hold the staged one to its point: each
//! payload field is read once per source.

use dedupe_core::session::{Session, SessionOptions};
use er_config::{Config, load_config_str};
use er_standardize::{
    acct_int_std_records_sql, acct_int_std_records_sql_staged, build_acct_int_std_records,
    build_acct_int_std_records_staged, build_int_std_records, build_int_std_records_staged,
    int_std_records_sql, int_std_records_sql_staged,
};

/// Every `input` in the er-std normalizer goldens (strings and nulls): the edge
/// cases each normalizer was written against, plus some for the others.
fn golden_inputs() -> Vec<Option<String>> {
    fn collect(value: &serde_json::Value, out: &mut Vec<Option<String>>) {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(input) = map.get("input") {
                    match input {
                        serde_json::Value::Null => out.push(None),
                        serde_json::Value::String(s) => out.push(Some(s.clone())),
                        _ => {}
                    }
                }
                map.values().for_each(|v| collect(v, out));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| collect(v, out)),
            _ => {}
        }
    }
    let mut inputs = Vec::new();
    for golden in [
        include_str!("../../er-std/tests/address_golden.json"),
        include_str!("../../er-std/tests/company_golden.json"),
        include_str!("../../er-std/tests/date_golden.json"),
        include_str!("../../er-std/tests/domain_golden.json"),
        include_str!("../../er-std/tests/email_golden.json"),
        include_str!("../../er-std/tests/name_golden.json"),
        include_str!("../../er-std/tests/phone_golden.json"),
        include_str!("../../er-std/tests/variants_golden.json"),
    ] {
        collect(&serde_json::from_str(golden).unwrap(), &mut inputs);
    }
    inputs.sort();
    inputs.dedup();
    inputs
}

/// A raw relation with, for every source and every golden input, one record
/// whose mapped fields all carry that input. Every normalizer sees every edge
/// case, including the ones meant for another.
fn seed_raw(session: &Session, config: &Config) -> usize {
    let inputs = golden_inputs();
    assert!(inputs.len() > 100, "the goldens supply the edge cases");
    let mut rows = Vec::new();
    for (source, spec) in &config.sources {
        for (i, input) in inputs.iter().enumerate() {
            let mut payload = serde_json::Map::new();
            for column in spec.columns.values() {
                payload.insert(
                    column.clone(),
                    input.clone().map_or(serde_json::Value::Null, Into::into),
                );
            }
            payload.insert(spec.record_id_column.clone(), format!("r{i}").into());
            payload.insert(spec.updated_at_column.clone(), "2026-01-01 00:00:00".into());
            payload.insert("unmapped".into(), input.clone().into());
            let lit = |s: &str| format!("'{}'", s.replace('\'', "''"));
            rows.push(format!(
                "({}, {}, {}::json, {}, 'b1', timestamp '2026-01-01 00:00:00')",
                lit(source),
                lit(&format!("r{i}")),
                lit(&serde_json::Value::Object(payload).to_string()),
                lit(&format!("h{i}")),
            ));
        }
    }
    session
        .execute_batch(&format!(
            "create or replace table raw as select * from (values {}) \
             as t(source_system, source_record_id, payload, content_hash, ingest_batch_id, ingested_at)",
            rows.join(",\n")
        ))
        .unwrap();
    rows.len()
}

fn seed_lexicon(session: &Session) {
    let values: Vec<String> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|line| {
            let (a, b) = line.split_once(',').unwrap();
            format!(
                "('{}', '{}', true)",
                a.replace('\'', "''"),
                b.replace('\'', "''")
            )
        })
        .collect();
    session
        .execute_batch(&format!(
            "create or replace table nickname_variants as select * from (values {}) \
             as t(variant_a, variant_b, active)",
            values.join(", ")
        ))
        .unwrap();
}

fn assert_same_rows(session: &Session, a: &str, b: &str, rows: usize) {
    for (x, y) in [(a, b), (b, a)] {
        let diff = session
            .query_strings(&format!(
                "select count(*) from (select * from {x} except all select * from {y})"
            ))
            .unwrap();
        assert_eq!(diff[0][0], "0", "{x} has rows {y} lacks");
    }
    assert_eq!(session.count(a).unwrap(), i64::try_from(rows).unwrap());
}

/// Each mapped payload field is extracted once per source arm. The inline
/// rendering extracts `phone` 38 times in one arm, and planning those copies
/// is what this rendering exists to avoid.
fn assert_each_field_read_once(sql: &str, config: &Config) {
    let mut sources: Vec<&String> = config.sources.keys().collect();
    sources.sort();
    let arms: Vec<&str> = sql.split("\nunion all\n").collect();
    assert_eq!(arms.len(), sources.len(), "one arm per source");
    for (arm, source) in arms.iter().zip(sources) {
        for column in config.sources[source].columns.values() {
            let extract = format!("json_extract_string(payload, '{column}')");
            assert_eq!(
                arm.matches(&extract).count(),
                1,
                "{source}: {extract} is computed once"
            );
        }
    }
}

fn person_configs() -> Vec<Config> {
    let base = load_config_str(include_str!("fixtures/test.yaml")).unwrap();
    // The optional branches too: plus-address stripping, placeholders, and a
    // cleanse rule wrapping one field.
    let mut rules = base.clone();
    rules.standardization.email_strip_plus_addressing =
        !base.standardization.email_strip_plus_addressing;
    rules.standardization.email_placeholders = vec!["test@test.com".into(), "none".into()];
    rules
        .replacement_dictionaries
        .insert("streets".into(), [("Street".into(), "St".into())].into());
    rules.transforms.insert(
        "address_line".into(),
        vec![er_config::TransformRule::NamedDictionary {
            dictionary: "streets".into(),
            mode: er_config::DictionaryMode::Words,
        }],
    );
    let mut gb = base.clone();
    gb.standardization.phone_default_region = "GB".into();
    vec![base, rules, gb]
}

#[test]
fn staged_standardization_equals_inline() {
    for config in person_configs() {
        let session = Session::open_in_memory(SessionOptions::deterministic()).unwrap();
        seed_lexicon(&session);
        let rows = seed_raw(&session, &config);
        let run_at = "2026-01-01 00:00:00";
        build_int_std_records(
            &session,
            &config,
            "raw",
            "nickname_variants",
            "inline",
            run_at,
        )
        .unwrap();
        build_int_std_records_staged(
            &session,
            &config,
            "raw",
            "nickname_variants",
            "staged",
            run_at,
        )
        .unwrap();
        assert_same_rows(&session, "inline", "staged", rows);
        assert_each_field_read_once(
            &int_std_records_sql_staged(&config, "raw", "nickname_variants", run_at),
            &config,
        );
    }
}

#[test]
fn staged_account_standardization_equals_inline() {
    let config = load_config_str(include_str!("fixtures/acct_test.yaml")).unwrap();
    let session = Session::open_in_memory(SessionOptions::deterministic()).unwrap();
    let rows = seed_raw(&session, &config);
    let run_at = "2026-01-01 00:00:00";
    build_acct_int_std_records(&session, &config, "raw", "inline", run_at).unwrap();
    build_acct_int_std_records_staged(&session, &config, "raw", "staged", run_at).unwrap();
    assert_same_rows(&session, "inline", "staged", rows);
    assert_each_field_read_once(
        &acct_int_std_records_sql_staged(&config, "raw", run_at),
        &config,
    );
}

/// The inline rendering, which the corpus is standardized with, is untouched:
/// it still reads its fields in place. (If it ever stops, the corpus SQL has
/// changed shape, and its goldens and the analyser's plan tests say whether
/// that is safe.)
#[test]
fn the_inline_rendering_still_reads_fields_in_place() {
    let person = load_config_str(include_str!("fixtures/test.yaml")).unwrap();
    let sql = int_std_records_sql(&person, "raw", "nickname_variants", "2026-01-01 00:00:00");
    assert!(sql.matches("json_extract_string(payload, 'phone')").count() > 1);
    assert!(!sql.contains("__std_"));
    let acct = load_config_str(include_str!("fixtures/acct_test.yaml")).unwrap();
    let sql = acct_int_std_records_sql(&acct, "raw", "2026-01-01 00:00:00");
    assert!(!sql.contains("__std_"));
}
