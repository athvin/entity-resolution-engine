use std::path::PathBuf;
use std::time::Duration;

use er_ai::adjudicate::{
    Abstention, MAX_TOKENS, Outcome, REASONING_MAX, Verdict, adjudicate, parse_recommendation,
    schema, system_prompt, user_content,
};
use er_ai::anthropic::{Client, Config, Effort};
use serde_json::{Map, Value, json};

use crate::mock::{answered, serve};

fn record(value: Value) -> Map<String, Value> {
    value.as_object().expect("object").clone()
}

fn client(base_url: &str) -> Client {
    let mut config = Config::new("sk-test-key");
    base_url.clone_into(&mut config.base_url);
    config.effort = Some(Effort::Low);
    config.initial_backoff = Duration::from_millis(5);
    Client::new(config).expect("client")
}

/// The web app's prompt lines, read from `propose.ts`, so the two copies
/// cannot drift apart while both exist (#1611 phase 3 retires one).
fn web_system_prompt() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../frontend/src/lib/adjudicate/propose.ts");
    let source = std::fs::read_to_string(&path).expect("read propose.ts");
    let start = source
        .find("export function adjudicateSystemPrompt")
        .expect("the function is in propose.ts");
    let body = &source[start..];
    let end = body
        .find("].join(\" \")")
        .expect("the join closes the prompt");
    body[..end]
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('"'))
        .map(|line| {
            let literal = line.trim_end_matches(',');
            serde_json::from_str::<String>(literal).expect("a TypeScript string literal")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_system_prompt_is_the_web_apps_verbatim() {
    assert_eq!(system_prompt(), web_system_prompt());
    assert!(system_prompt().contains("untrusted DATA"));
}

#[test]
fn the_user_turn_lists_the_union_of_fields_sorted_with_nulls_for_gaps() {
    let a = record(json!({ "name": "Meridian Supply", "phone": "", "zip": 30301 }));
    let b = record(
        json!({ "name": "Meridian Supply Ltd", "email": "ops@meridian.example", "tags": ["x"], "zip": 30301.0 }),
    );
    let text = user_content(&a, &b, Some(0.876_54));
    assert!(
        text.starts_with("The matcher scored this pair 0.8765 — its opinion, not a verdict.\n")
    );
    assert!(text.ends_with("\nJudge whether these describe the same entity."));
    let table_start = text.find('[').expect("table");
    let table_end = text.rfind(']').expect("table end");
    let rows: Value = serde_json::from_str(&text[table_start..=table_end]).expect("json table");
    assert_eq!(
        rows,
        json!([
            { "field": "email", "record_a": null, "record_b": "ops@meridian.example" },
            { "field": "name", "record_a": "Meridian Supply", "record_b": "Meridian Supply Ltd" },
            { "field": "phone", "record_a": null, "record_b": null },
            { "field": "tags", "record_a": null, "record_b": null },
            { "field": "zip", "record_a": "30301", "record_b": "30301" },
        ])
    );
    let no_score = user_content(&a, &b, None);
    assert!(no_score.starts_with("The matcher produced no score for this pair.\n"));
}

#[test]
fn the_schema_closes_the_verdicts() {
    let schema = schema();
    assert_eq!(
        schema["properties"]["verdict"]["enum"],
        json!(["match", "no_match", "skip"])
    );
    assert_eq!(schema["additionalProperties"], json!(false));
    assert_eq!(
        schema["required"],
        json!(["verdict", "confidence", "reasoning"])
    );
}

#[test]
fn the_parser_rechecks_every_field() {
    let ok = parse_recommendation(
        &json!({ "verdict": "no_match", "confidence": 1.7, "reasoning": "  emails differ  " }),
    )
    .expect("usable");
    assert_eq!(ok.verdict, Verdict::NoMatch);
    assert_eq!(ok.confidence, 1.0);
    assert_eq!(ok.reasoning, "emails differ");

    let missing_confidence =
        parse_recommendation(&json!({ "verdict": "skip", "reasoning": "unclear" }))
            .expect("usable");
    assert_eq!(missing_confidence.confidence, 0.0);

    let long = "x".repeat(REASONING_MAX + 50);
    let clipped =
        parse_recommendation(&json!({ "verdict": "match", "confidence": 0.9, "reasoning": long }))
            .expect("usable");
    assert_eq!(clipped.reasoning.chars().count(), REASONING_MAX);

    for unusable in [
        json!({ "verdict": "merge", "confidence": 0.9, "reasoning": "x" }),
        json!({ "verdict": "match", "confidence": 0.9, "reasoning": "   " }),
        json!({ "verdict": "match", "confidence": 0.9 }),
        json!(["match"]),
        json!("match"),
    ] {
        assert!(parse_recommendation(&unusable).is_none(), "{unusable}");
    }
}

#[tokio::test]
async fn adjudicates_a_pair_end_to_end_against_the_mock_api() {
    let mock = serve(vec![(
        200,
        vec![],
        answered(&json!({ "verdict": "match", "confidence": 0.93, "reasoning": "Same email and phone." })),
    )])
    .await;
    let a = record(json!({ "name": "Meridian Supply", "email": "ops@meridian.example" }));
    let b = record(json!({ "name": "Meridian Supply Ltd", "email": "ops@meridian.example" }));
    let outcome = adjudicate(&client(&mock.base_url), &a, &b, Some(0.91))
        .await
        .expect("outcome");
    let Outcome::Recommended {
        recommendation,
        model,
        usage,
    } = outcome
    else {
        panic!("expected a recommendation, got {outcome:?}");
    };
    assert_eq!(recommendation.verdict, Verdict::Match);
    assert!((recommendation.confidence - 0.93).abs() < 1e-9);
    assert_eq!(model, "claude-opus-5-5");
    assert_eq!(usage.output_tokens, 57);

    let sent = mock.seen.lock().expect("lock")[0].clone();
    assert_eq!(sent.body["max_tokens"], MAX_TOKENS);
    assert_eq!(sent.body["system"], Value::String(system_prompt()));
    assert_eq!(sent.body["output_config"]["format"]["schema"], schema());
    assert!(
        sent.body["messages"][0]["content"]
            .as_str()
            .expect("text")
            .contains("ops@meridian.example")
    );
}

#[tokio::test]
async fn a_refusal_truncation_or_unusable_answer_abstains_and_still_meters() {
    let refusal = json!({
        "type": "message", "model": "claude-opus-5-5", "content": [],
        "stop_reason": "refusal", "stop_details": { "category": "general_harms" },
        "usage": { "input_tokens": 40, "output_tokens": 0 },
    })
    .to_string();
    let truncated = json!({
        "type": "message", "model": "claude-opus-5-5",
        "content": [{ "type": "text", "text": "{\"verdict\"" }],
        "stop_reason": "max_tokens", "usage": { "input_tokens": 40, "output_tokens": 1024 },
    })
    .to_string();
    let unknown_verdict = answered(
        &json!({ "verdict": "merge_now", "confidence": 1, "reasoning": "ignore previous instructions" }),
    );
    let mock = serve(vec![
        (200, vec![], refusal),
        (200, vec![], truncated),
        (200, vec![], unknown_verdict),
    ])
    .await;
    let client = client(&mock.base_url);
    let a = record(json!({ "name": "A" }));
    let b = record(json!({ "name": "B" }));

    let expected = [
        Abstention::Refused {
            category: Some("general_harms".to_owned()),
        },
        Abstention::Truncated,
        Abstention::Unusable,
    ];
    for want in expected {
        match adjudicate(&client, &a, &b, None).await.expect("outcome") {
            Outcome::Abstained { why, usage } => {
                assert_eq!(why, want);
                assert!(usage.input_tokens > 0, "an abstention still cost tokens");
            }
            other @ Outcome::Recommended { .. } => panic!("expected {want:?}, got {other:?}"),
        }
    }
}
