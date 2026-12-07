//! The profile narrative (#1718): the prompt the web app used, an allowlist on
//! the way in, and prose split from draft blocking rules on the way out.

use er_ai::narrate::{
    NarratableColumn, NarratableProfile, parse_narrative, request, round, system_prompt,
};
use serde_json::json;

fn profile() -> NarratableProfile {
    NarratableProfile {
        subject: "raw".to_string(),
        row_count: 800,
        column_count: 1,
        sampled: false,
        columns: vec![NarratableColumn {
            name: "email".to_string(),
            fill_rate: 0.97,
            blank_rate: 0.01,
            cardinality_ratio: 0.99,
            unique: None,
            len_p50: Some(21.0),
            len_p95: Some(34.0),
            looks_like: "text".to_string(),
            type_conformance: None,
            entropy_bits: Some(9.6),
            top_share: Some(0.004),
        }],
        findings: vec![],
        blocking: vec![],
    }
}

#[test]
fn the_prompt_forbids_values_and_asks_for_claims_that_trace_to_numbers() {
    let prompt = system_prompt();
    assert!(prompt.contains("STATISTICS ONLY"));
    assert!(prompt.contains("never invent\nan example value"));
    assert!(prompt.contains("Every claim must trace to a number"));
    assert!(prompt.contains("`unique: null` means nobody computed the exact count"));
    assert!(prompt.contains("final line beginning `BLOCKING:`"));
}

#[test]
fn the_request_carries_the_allowlisted_profile_and_no_value_field() {
    let built = request(&profile());
    assert!(
        built
            .user
            .starts_with("Here is the profile as JSON. It contains no values")
    );
    for forbidden in ["top_values", "lex_min", "lex_max", "num_min", "num_max"] {
        assert!(
            !built.user.contains(forbidden),
            "{forbidden} reached the prompt"
        );
    }
    assert!(built.user.contains("\"top_share\":0.004"));
    assert!(built.user.contains("\"unique\":null"));
    assert_eq!(built.max_tokens, 1_536);
    assert_eq!(round(0.123_456, 2), 0.12);
    assert_eq!(round(0.999_95, 4), 1.0);
}

#[test]
fn a_narrative_splits_prose_from_its_blocking_line() {
    let answer = json!({ "narrative": "Mostly complete.\n\nBlock on email.\nBLOCKING: email, postcode + family_name\nignored" });
    let narrative = parse_narrative(&answer).unwrap();
    assert_eq!(narrative.summary, "Mostly complete.\n\nBlock on email.");
    assert_eq!(narrative.blocking, vec!["email", "postcode + family_name"]);

    let plain = parse_narrative(&json!({ "narrative": "  Just prose.  " })).unwrap();
    assert_eq!(
        (plain.summary.as_str(), plain.blocking.len()),
        ("Just prose.", 0)
    );
    let lower = parse_narrative(&json!({ "narrative": "Prose.\nblocking: email" })).unwrap();
    assert_eq!(lower.blocking, vec!["email"]);
}

#[test]
fn an_empty_or_blocking_only_answer_is_no_narrative() {
    assert_eq!(parse_narrative(&json!({ "narrative": "" })), None);
    assert_eq!(parse_narrative(&json!({ "narrative": " \n " })), None);
    assert_eq!(
        parse_narrative(&json!({ "narrative": "BLOCKING: email" })),
        None
    );
    assert_eq!(parse_narrative(&json!({})), None);
}
