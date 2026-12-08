use std::time::Duration;

use er_ai::anthropic::{Client, Config, Effort};
use er_ai::source_analysis::{
    Abstention, ColumnStats, GrainWarning, HeaderMapping, Outcome, SourceProfile, analyse,
    baseline, canonical_attributes, header_mapping, parse_analysis, request, shape_of,
};
use serde_json::json;

use crate::mock::{answered, serve};

fn client(base_url: &str) -> Client {
    let mut config = Config::new("sk-test-key");
    base_url.clone_into(&mut config.base_url);
    config.effort = Some(Effort::Low);
    config.initial_backoff = Duration::from_millis(5);
    Client::new(config).expect("client")
}

fn column(name: &str, fill: f64, distinct: f64, shapes: &[&str]) -> ColumnStats {
    ColumnStats {
        name: name.to_string(),
        fill_rate: fill,
        distinct_ratio: Some(distinct),
        shapes: shapes.iter().map(|s| (*s).to_string()).collect(),
        ..ColumnStats::default()
    }
}

/// An account CSV with headers the name table cannot read: the identifier is
/// `acct_ref`, the change time `chg`, the company `nm_1`, the website `www`.
fn unusual_accounts() -> SourceProfile {
    let mut changed = column("chg", 1.0, 0.4, &["9-9-9"]);
    changed.parses_as_date = Some(1.0);
    changed.parses_as_timestamp = Some(0.0);
    let mut ts = column("last_modified", 1.0, 0.7, &["9-9-9 9:9:9"]);
    ts.parses_as_timestamp = Some(0.98);
    SourceProfile {
        entity_type: "account".to_string(),
        row_count: 1200,
        columns: vec![
            column("acct_ref", 1.0, 1.0, &["a-9"]),
            column("nm_1", 0.99, 0.97, &["a a", "a"]),
            column("www", 0.8, 0.95, &["aaa.a.a", "a.a"]),
            column("tel_no", 0.7, 0.9, &["(9) 9-9", "9-9-9"]),
            column("city", 0.9, 0.2, &["a", "a a"]),
            column("segment", 1.0, 0.01, &["a"]),
            ts,
            changed,
        ],
    }
}

#[test]
fn a_shape_carries_structure_never_content() {
    assert_eq!(shape_of("jane.doe@acme.com"), "a.a@a.a");
    assert_eq!(shape_of("Jane"), shape_of("Jonathan"));
    assert_eq!(shape_of("(415) 555-0100"), "(9) 9-9");
    assert_eq!(shape_of("  "), "");
    assert_eq!(shape_of("José"), "a", "a non-ASCII letter is a letter too");
    assert_eq!(shape_of(&shape_of("2024-01-02")), shape_of("2024-01-02"));
    assert!(shape_of(&"a-".repeat(100)).chars().count() <= 40);
}

#[test]
fn the_baseline_finds_the_key_and_the_change_time_from_the_statistics() {
    let found = baseline(&unusual_accounts());
    // `acct_ref` is the one unique, always-present column; `segment` is full
    // but not distinct, and is no key however it is named.
    assert_eq!(found.record_key.len(), 1);
    assert_eq!(found.record_key[0].column, "acct_ref");
    assert_eq!(found.record_key[0].basis, "profile");
    // A change time must parse as one AND be named like one: `chg` parses as a
    // date but could be any date (a birth date, an open date).
    assert_eq!(found.updated_at.len(), 1);
    assert_eq!(found.updated_at[0].column, "last_modified");
    // The name table maps what it can read and nothing else.
    let mapped: Vec<(&str, &str)> = found
        .mappings
        .iter()
        .map(|m| (m.attribute.as_str(), m.column.as_str()))
        .collect();
    assert_eq!(mapped, vec![("phone", "tel_no"), ("addr_city", "city")]);
}

#[test]
fn the_model_fills_the_gaps_and_every_answer_is_rechecked() {
    let profile = unusual_accounts();
    let settled = baseline(&profile);
    let answer = json!({
        "record_key": [
            { "column": "acct_ref", "confidence": 0.97, "reason": "Unique per row." },
            // Not unique by the profile's own measure: refused whatever the
            // model says.
            { "column": "segment", "confidence": 0.9, "reason": "Looks like a key." },
            { "column": "ghost", "confidence": 0.9, "reason": "Not in the file." },
        ],
        "updated_at": [
            { "column": "chg", "confidence": 0.6, "reason": "A date column named change." },
            { "column": "nm_1", "confidence": 0.9, "reason": "Not a time at all." },
        ],
        "mappings": [
            { "attribute": "company_name", "column": "nm_1", "confidence": 0.85, "reason": "Two words, nearly unique." },
            { "attribute": "domain", "column": "www", "confidence": 0.9, "reason": "Domain-shaped values." },
            // Already settled by the name table: confirmed, not duplicated.
            { "attribute": "phone", "column": "tel_no", "confidence": 0.95, "reason": "Phone-shaped." },
            // A second column for a settled attribute: refused.
            { "attribute": "addr_city", "column": "segment", "confidence": 0.5, "reason": "Maybe." },
            // Not an account attribute: refused.
            { "attribute": "given_name", "column": "segment", "confidence": 0.5, "reason": "Maybe." },
            // The key column is not an attribute.
            { "attribute": "addr_postal", "column": "acct_ref", "confidence": 0.5, "reason": "Maybe." },
            { "attribute": "addr_region", "column": "city", "confidence": 0.5, "reason": "" },
        ],
        "cleanup": [
            { "attribute": "phone", "op": "strip", "chars": "()- a9", "reason": "Punctuation varies." },
            { "attribute": "domain", "op": "lower", "chars": "", "reason": "Case varies." },
            { "attribute": "domain", "op": "regex_replace", "chars": "", "reason": "Not allowed." },
            // An unmapped attribute takes no cleanup.
            { "attribute": "addr_street", "op": "trim", "chars": "", "reason": "Padded." },
            { "attribute": "phone", "op": "strip", "chars": "abc", "reason": "Letters only." },
        ],
    });
    let analysis = parse_analysis(&answer, &profile, &settled).expect("the agreed shape");

    let keys: Vec<&str> = analysis
        .record_key
        .iter()
        .map(|k| k.column.as_str())
        .collect();
    assert_eq!(keys, vec!["acct_ref"]);
    assert_eq!(
        analysis.record_key[0].basis, "model",
        "confirmed by the model"
    );
    assert!((analysis.record_key[0].confidence - 0.97).abs() < 1e-9);

    let times: Vec<&str> = analysis
        .updated_at
        .iter()
        .map(|t| t.column.as_str())
        .collect();
    assert_eq!(times, vec!["last_modified", "chg"], "ranked by confidence");

    let mut mapped: Vec<(&str, &str)> = analysis
        .mappings
        .iter()
        .map(|m| (m.attribute.as_str(), m.column.as_str()))
        .collect();
    mapped.sort_unstable();
    assert_eq!(
        mapped,
        vec![
            ("addr_city", "city"),
            ("company_name", "nm_1"),
            ("domain", "www"),
            ("phone", "tel_no"),
        ]
    );

    let cleanup: Vec<(String, String)> = analysis
        .cleanup
        .iter()
        .map(|c| (c.attribute.clone(), c.rule.to_string()))
        .collect();
    assert_eq!(
        cleanup,
        vec![
            (
                "phone".to_string(),
                r#"{"chars":"()- ","op":"strip"}"#.to_string()
            ),
            ("domain".to_string(), r#"{"op":"lower"}"#.to_string()),
        ],
        "only the closed operations, on mapped attributes, never stripping letters or digits"
    );

    assert!(parse_analysis(&json!("not an object"), &profile, &settled).is_none());
}

#[test]
fn only_statistics_and_shapes_cross_the_wire() {
    // The profile type has no field for a value; this pins what the request
    // is built from so a field added later is seen here first.
    let profile = unusual_accounts();
    let built = request(&profile, &baseline(&profile));
    let sent = format!("{}\n{}", built.system, built.user);
    let columns: serde_json::Value = serde_json::to_value(&profile.columns).unwrap();
    for col in columns.as_array().unwrap() {
        let keys: Vec<&String> = col.as_object().unwrap().keys().collect();
        for key in keys {
            assert!(
                [
                    "name",
                    "fill_rate",
                    "distinct_ratio",
                    "distinct_ratio_approx",
                    "shapes",
                    "parses_as_integer",
                    "parses_as_number",
                    "parses_as_date",
                    "parses_as_timestamp",
                    "parses_as_boolean",
                    "length_avg",
                    "length_max",
                    "letter_case",
                    "padded_share",
                ]
                .contains(&key.as_str()),
                "an unreviewed column field would reach the model: {key}"
            );
        }
    }
    assert!(sent.contains("acct_ref"), "column names are the question");
    assert!(sent.contains("untrusted DATA"));
}

#[tokio::test]
async fn an_analysis_runs_end_to_end_and_an_abstention_keeps_only_the_baseline() {
    let answer = json!({
        "record_key": [],
        "updated_at": [],
        "mappings": [
            { "attribute": "company_name", "column": "nm_1", "confidence": 0.85, "reason": "Two words." },
        ],
        "cleanup": [],
    });
    let refusal = json!({
        "id": "msg_refused", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": [], "stop_reason": "refusal", "stop_details": { "category": "cyber" },
        "usage": { "input_tokens": 300, "output_tokens": 0 },
    })
    .to_string();
    let mock = serve(vec![
        (200, vec![], answered(&answer)),
        (200, vec![], refusal),
    ])
    .await;
    let profile = unusual_accounts();

    let first = analyse(&client(&mock.base_url), &profile, Vec::new())
        .await
        .expect("a reply");
    let Outcome::Analysed {
        analysis, usage, ..
    } = first
    else {
        panic!("an analysis");
    };
    assert!(
        analysis
            .mappings
            .iter()
            .any(|m| m.attribute == "company_name")
    );
    assert_eq!(usage.input_tokens, 812);

    let second = analyse(&client(&mock.base_url), &profile, Vec::new())
        .await
        .expect("a reply");
    let Outcome::Abstained {
        baseline,
        why,
        usage,
    } = second
    else {
        panic!("an abstention");
    };
    assert_eq!(
        why,
        Abstention::Refused {
            category: Some("cyber".to_string())
        }
    );
    assert_eq!(usage.input_tokens, 300, "a refusal still cost tokens");
    assert!(
        baseline.mappings.iter().all(|m| m.basis == "profile"),
        "an abstention adds nothing the model said"
    );

    let seen = mock.seen.lock().unwrap();
    let body = &seen[0].body;
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    let user = body["messages"][0]["content"].as_str().unwrap();
    assert!(
        user.contains("phone <- tel_no"),
        "the settled mapping is stated: {user}"
    );
}

/// A contacts export: one row per person, with the company they work for.
fn contacts_in_an_account_dataset() -> SourceProfile {
    SourceProfile {
        entity_type: "account".to_string(),
        row_count: 3000,
        columns: vec![
            column("contact_id", 1.0, 1.0, &["a-9"]),
            column("first_name", 0.98, 0.3, &["a"]),
            column("last_name", 0.99, 0.6, &["a"]),
            column("email", 0.9, 0.99, &["a.a@a.a"]),
            column("company", 1.0, 0.2, &["a a"]),
            column("title", 0.7, 0.1, &["a a"]),
        ],
    }
}

#[test]
fn the_models_grain_reading_needs_evidence_that_exists() {
    let profile = unusual_accounts();
    let settled = baseline(&profile);
    let answer = |fit: serde_json::Value| {
        json!({
            "record_key": [], "updated_at": [], "mappings": [], "cleanup": [],
            "grain_fit": fit,
        })
    };

    // A misfit with real evidence becomes a warning the names did not raise.
    let misfit = parse_analysis(
        &answer(json!({
            "fits": false, "confidence": 0.7,
            "reason": "One row per order: the key repeats per account.",
            "evidence": ["segment", "ghost"],
        })),
        &profile,
        &settled,
    )
    .unwrap();
    assert_eq!(misfit.grain.len(), 1);
    assert_eq!(misfit.grain[0].code, "grain_mismatch");
    assert_eq!(
        misfit.grain[0].evidence,
        vec!["segment"],
        "a column not in the file is dropped"
    );

    // A misfit nobody can point at is not one.
    let unevidenced = parse_analysis(
        &answer(json!({ "fits": false, "confidence": 0.9, "reason": "A hunch.", "evidence": [] })),
        &profile,
        &settled,
    )
    .unwrap();
    assert_eq!(unevidenced.grain, Vec::new());

    // "Fits" never clears a warning the measured checks raised.
    let contacts = contacts_in_an_account_dataset();
    let mut contacts_settled = baseline(&contacts);
    contacts_settled.grain = vec![GrainWarning {
        code: "finer_grain",
        message: "Person columns in an account dataset.".to_string(),
        evidence: vec!["first_name".to_string(), "last_name".to_string()],
        confidence: 0.8,
        basis: "profile",
    }];
    let fits = parse_analysis(
        &answer(
            json!({ "fits": true, "confidence": 0.9, "reason": "Looks fine.", "evidence": [] }),
        ),
        &contacts,
        &contacts_settled,
    )
    .unwrap();
    assert_eq!(fits.grain.len(), 1);
    assert_eq!(fits.grain[0].basis, "profile");

    // And a confirming misfit merges its evidence into the baseline's warning.
    let confirmed = parse_analysis(
        &answer(json!({
            "fits": false, "confidence": 0.95,
            "reason": "People with their employer.",
            "evidence": ["title", "first_name"],
        })),
        &contacts,
        &contacts_settled,
    )
    .unwrap();
    assert_eq!(confirmed.grain.len(), 1);
    assert_eq!(confirmed.grain[0].code, "finer_grain");
    assert_eq!(confirmed.grain[0].basis, "model");
    assert_eq!(
        confirmed.grain[0].evidence,
        vec!["first_name", "last_name", "title"]
    );
    assert!((confirmed.grain[0].confidence - 0.95).abs() < 1e-9);
}

#[test]
fn in_a_small_file_uniqueness_alone_does_not_make_a_key() {
    // Twelve rows: every column is unique, and only the identifier is a key.
    let mut stamp = column("last_mod_dt", 1.0, 1.0, &["9-9-9"]);
    stamp.parses_as_date = Some(1.0);
    let profile = SourceProfile {
        entity_type: "account".to_string(),
        row_count: 12,
        columns: vec![
            column("acct_ref", 1.0, 1.0, &["a-9"]),
            column("nm_1", 1.0, 1.0, &["a a"]),
            column("tel_no", 1.0, 1.0, &["(9) 9-9"]),
            column("www", 1.0, 1.0, &["a.a"]),
            column("batch", 1.0, 1.0, &["a9"]),
            stamp,
        ],
    };
    let keys: Vec<(String, f64)> = baseline(&profile)
        .record_key
        .into_iter()
        .map(|k| (k.column, k.confidence))
        .collect();
    // `tel_no` reads like "a number" but the name table reads it as a phone;
    // the change time parses as a date; `nm_1` and `www` carry no digits.
    // `batch` is unnamed but code-shaped, so it is offered at low confidence.
    assert_eq!(
        keys,
        vec![("acct_ref".to_string(), 0.9), ("batch".to_string(), 0.5)]
    );
}

#[test]
fn header_proposal_preserves_aliases_and_handles_collisions() {
    let headers = "erp_ID,fname,lname,E-mail Address,zip,last modified,   ,phone,phone,unknown"
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let proposal = header_mapping("person", &headers);
    assert_eq!(proposal.record_id, Some("erp_ID"));
    assert_eq!(proposal.updated_at, Some("last modified"));
    assert_eq!(
        proposal.mapping,
        [
            ("given_name", "fname"),
            ("family_name", "lname"),
            ("email", "E-mail Address"),
            ("addr_postal", "zip")
        ]
    );
    let headers = "ID,ID,Phone_ID,phone,email_phone,city,zip"
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let proposal = header_mapping("person", &headers);
    assert_eq!(proposal.record_id, Some("Phone_ID"));
    assert_eq!(proposal.updated_at, None);
    assert_eq!(
        proposal.mapping,
        [
            ("email", "email_phone"),
            ("phone", "phone"),
            ("addr_city", "city"),
            ("addr_postal", "zip")
        ]
    );
}

#[test]
fn account_and_person_tour_files_open_fully_mapped() {
    for (kind, file) in [
        (
            "person",
            include_str!("../../../../frontend/public/samples/meridian-sample-person.csv"),
        ),
        (
            "account",
            include_str!("../../../../frontend/public/samples/meridian-sample-account.csv"),
        ),
    ] {
        let header = file
            .lines()
            .next()
            .unwrap()
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let proposal = header_mapping(kind, &header);
        assert_eq!(proposal.record_id, Some(header[0].as_str()));
        assert_eq!(proposal.updated_at, Some("updated_at"));
        assert_eq!(
            proposal
                .mapping
                .iter()
                .map(|(attribute, _)| *attribute)
                .collect::<Vec<_>>(),
            canonical_attributes(kind)
        );
    }
}

#[test]
fn static_demo_opens_with_the_dataset_specific_proposal() {
    let headers = "Acct ID,Acct Name,DBA,Web,Ph#,Addr1,Locality,St,Post Cd,Owner"
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let proposal = header_mapping("account", &headers);
    assert_eq!(
        proposal,
        HeaderMapping {
            record_id: None,
            updated_at: None,
            mapping: Vec::new()
        }
    );
    let headers = "contact_id,first_name,last_name,company,website,phone,street,city,state,zip"
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let account = header_mapping("account", &headers);
    assert_eq!(account.record_id, Some("contact_id"));
    assert_eq!(
        account.mapping,
        [
            ("company_name", "company"),
            ("domain", "website"),
            ("phone", "phone"),
            ("addr_street", "street"),
            ("addr_city", "city"),
            ("addr_region", "state"),
            ("addr_postal", "zip")
        ]
    );
    let person = header_mapping("person", &headers);
    assert!(person.mapping.contains(&("given_name", "first_name")));
    assert!(
        !person
            .mapping
            .iter()
            .any(|(attribute, _)| *attribute == "company_name")
    );
}
