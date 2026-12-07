use std::collections::BTreeMap;
use std::time::Duration;

use er_ai::anthropic::{Client, Config, Effort};
use er_ai::survivorship::{
    Abstention, AttributeContest, AttributeStats, Outcome, SourceSummary, SurvivorshipProfile,
    baseline, parse_suggestion, request, suggest,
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

fn stats(attribute: &str, source: &str, agreement: f64, valid: Option<f64>) -> AttributeStats {
    AttributeStats {
        attribute: attribute.to_string(),
        source: source.to_string(),
        records: 20,
        fill_rate: 1.0,
        valid_rate: valid,
        shared_entities: 20,
        agreement: Some(agreement),
    }
}

/// Three sources over twenty shared people. `crm`'s emails are stale (its
/// records are the oldest, and the other two agree with each other);
/// `billing`'s phones are stale even though its records are the newest.
fn stale_emails_and_phones() -> SurvivorshipProfile {
    let chain = |rules: &[&str]| rules.iter().map(|r| (*r).to_string()).collect::<Vec<_>>();
    SurvivorshipProfile {
        entity_type: "person".to_string(),
        sources: vec![
            SourceSummary {
                name: "crm".to_string(),
                priority_rank: Some(1),
                records: 20,
            },
            SourceSummary {
                name: "billing".to_string(),
                priority_rank: Some(2),
                records: 20,
            },
            SourceSummary {
                name: "webforms".to_string(),
                priority_rank: Some(3),
                records: 20,
            },
        ],
        current: BTreeMap::from([
            ("email".to_string(), chain(&["source_priority"])),
            ("phone_e164".to_string(), chain(&["recency"])),
            ("given_name".to_string(), chain(&["source_priority"])),
        ]),
        contests: vec![
            AttributeContest {
                attribute: "email".to_string(),
                contested_entities: 20,
                newest_agrees: Some(1.0),
            },
            AttributeContest {
                attribute: "phone_e164".to_string(),
                contested_entities: 20,
                newest_agrees: Some(0.0),
            },
            AttributeContest {
                attribute: "given_name".to_string(),
                contested_entities: 0,
                newest_agrees: None,
            },
        ],
        stats: vec![
            stats("email", "crm", 0.0, Some(1.0)),
            stats("email", "billing", 1.0, Some(1.0)),
            stats("email", "webforms", 1.0, Some(1.0)),
            stats("phone_e164", "crm", 1.0, Some(1.0)),
            stats("phone_e164", "billing", 0.0, Some(1.0)),
            stats("phone_e164", "webforms", 1.0, Some(1.0)),
            stats("given_name", "crm", 1.0, None),
            stats("given_name", "billing", 1.0, None),
            stats("given_name", "webforms", 1.0, None),
        ],
    }
}

#[test]
fn stale_emails_pick_recency_and_stale_phones_pick_the_fresher_source() {
    let suggestion = baseline(&stale_emails_and_phones());

    let email = suggestion
        .rules
        .iter()
        .find(|r| r.attribute == "email")
        .expect("email is suggested");
    assert_eq!(email.suggested, vec!["recency", "source_priority"]);
    assert!(
        email.reason.contains("most recent record") && email.reason.contains("100%"),
        "{}",
        email.reason
    );

    let phone = suggestion
        .rules
        .iter()
        .find(|r| r.attribute == "phone_e164")
        .expect("phone is suggested");
    assert_eq!(phone.suggested, vec!["source_priority", "recency"]);
    assert!(phone.reason.contains("billing"), "{}", phone.reason);

    // The fresher sources for phone go ahead of `billing`.
    let trust = suggestion.trust.expect("a trust order");
    let order: Vec<&str> = trust.order.iter().map(|r| r.source.as_str()).collect();
    assert_eq!(order, vec!["crm", "webforms", "billing"]);
    assert_eq!(trust.order[2].current_rank, Some(2));
    assert!(trust.reason.contains("phone_e164"), "{}", trust.reason);

    // An attribute nobody disagrees on is left alone.
    assert!(!suggestion.rules.iter().any(|r| r.attribute == "given_name"));
}

#[test]
fn a_validity_gap_puts_validated_first() {
    let mut profile = stale_emails_and_phones();
    for s in &mut profile.stats {
        if s.attribute == "email" && s.source == "crm" {
            s.valid_rate = Some(0.6);
        }
    }
    let email = baseline(&profile)
        .rules
        .into_iter()
        .find(|r| r.attribute == "email")
        .unwrap();
    assert_eq!(
        email.suggested,
        vec!["validated", "recency", "source_priority"]
    );
}

#[test]
fn the_models_answer_is_rechecked_and_the_statistics_stand() {
    let profile = stale_emails_and_phones();
    let settled = baseline(&profile);
    let answer = json!({
        "rules": [
            // Contradicts the statistics: the settled chain stands.
            { "attribute": "email", "rules": ["source_priority"], "confidence": 0.9, "reason": "Trust crm." },
            // Confirms: the basis says so.
            { "attribute": "phone_e164", "rules": ["source_priority", "recency"], "confidence": 0.95, "reason": "Agreed." },
            // Fills a gap.
            { "attribute": "given_name", "rules": ["completeness", "source_priority"], "confidence": 0.6, "reason": "Fuller names." },
            // Not the dataset's attribute, a rule nobody knows, a value list,
            // validated with no validity rate: all dropped.
            { "attribute": "company_name", "rules": ["recency"], "confidence": 0.9, "reason": "x" },
        ],
        "trust": { "order": ["webforms", "crm"], "reason": "Not every source." },
    });
    let merged = parse_suggestion(&answer, &profile, &settled).expect("the agreed shape");
    let chain = |attribute: &str| {
        merged
            .rules
            .iter()
            .find(|r| r.attribute == attribute)
            .map(|r| (r.suggested.clone(), r.basis))
    };
    assert_eq!(
        chain("email"),
        Some((
            vec!["recency".to_string(), "source_priority".to_string()],
            "profile"
        ))
    );
    assert_eq!(
        chain("phone_e164"),
        Some((
            vec!["source_priority".to_string(), "recency".to_string()],
            "model"
        ))
    );
    assert_eq!(
        chain("given_name"),
        Some((
            vec!["completeness".to_string(), "source_priority".to_string()],
            "model"
        ))
    );
    assert_eq!(chain("company_name"), None);
    // The settled trust order stands; an order that drops a source never would.
    assert_eq!(merged.trust, settled.trust);

    let mut bare = stale_emails_and_phones();
    bare.contests.retain(|c| c.attribute == "given_name");
    let bare_settled = baseline(&bare);
    let refused = parse_suggestion(
        &json!({
            "rules": [
                { "attribute": "given_name", "rules": ["prioritized:A|B"], "confidence": 0.9, "reason": "x" },
                { "attribute": "given_name", "rules": ["validated"], "confidence": 0.9, "reason": "x" },
                { "attribute": "given_name", "rules": ["sum"], "confidence": 0.9, "reason": "x" },
            ],
            "trust": { "order": ["webforms", "crm", "billing", "ghost"], "reason": "x" },
        }),
        &bare,
        &bare_settled,
    )
    .unwrap();
    assert_eq!(refused.rules, Vec::new());
    assert_eq!(refused.trust, None);

    let permuted = parse_suggestion(
        &json!({ "rules": [], "trust": { "order": ["webforms", "crm", "billing"], "reason": "Webforms is newest." } }),
        &bare,
        &bare_settled,
    )
    .unwrap();
    let order: Vec<String> = permuted
        .trust
        .expect("a permutation is accepted")
        .order
        .into_iter()
        .map(|r| r.source)
        .collect();
    assert_eq!(order, vec!["webforms", "crm", "billing"]);
    assert!(parse_suggestion(&json!([]), &bare, &bare_settled).is_none());
}

#[test]
fn only_statistics_cross_the_wire() {
    let profile = stale_emails_and_phones();
    let built = request(&profile, &baseline(&profile));
    let sent: serde_json::Value = serde_json::to_value(&profile).unwrap();
    for stat in sent["stats"].as_array().unwrap() {
        for key in stat.as_object().unwrap().keys() {
            assert!(
                [
                    "attribute",
                    "source",
                    "records",
                    "fill_rate",
                    "valid_rate",
                    "shared_entities",
                    "agreement"
                ]
                .contains(&key.as_str()),
                "an unreviewed statistic would reach the model: {key}"
            );
        }
    }
    assert!(built.user.contains("phone_e164"));
    assert!(built.system.contains("untrusted DATA"));
}

#[tokio::test]
async fn a_suggestion_runs_end_to_end_and_an_abstention_keeps_the_baseline() {
    let answer = json!({
        "rules": [
            { "attribute": "given_name", "rules": ["completeness"], "confidence": 0.7, "reason": "Fuller." },
        ],
        "trust": { "order": [], "reason": "No change." },
    });
    let refusal = json!({
        "id": "msg_refused", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": [], "stop_reason": "refusal", "stop_details": null,
        "usage": { "input_tokens": 200, "output_tokens": 0 },
    })
    .to_string();
    let mock = serve(vec![
        (200, vec![], answered(&answer)),
        (200, vec![], refusal),
    ])
    .await;
    let profile = stale_emails_and_phones();

    let Outcome::Suggested { suggestion, .. } = suggest(&client(&mock.base_url), &profile)
        .await
        .expect("a reply")
    else {
        panic!("a suggestion");
    };
    assert!(suggestion.rules.iter().any(|r| r.attribute == "given_name"));
    assert!(suggestion.trust.is_some(), "the statistics' order stands");

    let Outcome::Abstained {
        baseline,
        why,
        usage,
    } = suggest(&client(&mock.base_url), &profile)
        .await
        .expect("a reply")
    else {
        panic!("an abstention");
    };
    assert_eq!(why, Abstention::Refused { category: None });
    assert_eq!(usage.input_tokens, 200);
    assert!(baseline.rules.iter().all(|r| r.basis == "profile"));

    let seen = mock.seen.lock().unwrap();
    assert_eq!(
        seen[0].body["output_config"]["format"]["type"],
        "json_schema"
    );
}
