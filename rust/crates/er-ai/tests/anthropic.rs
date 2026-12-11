use std::time::Duration;

use er_ai::anthropic::{
    API_VERSION, CallError, Client, Config, Effort, FALLBACK_BETA, JsonRequest, Reply, Usage,
};
use er_ai::streaming::ChatRequest;
use serde_json::json;

use crate::mock::{answered, serve};

fn config(base_url: &str, model: &str) -> Config {
    let mut config = Config::new("sk-test-key");
    base_url.clone_into(&mut config.base_url);
    model.clone_into(&mut config.model);
    config.effort = Some(Effort::Low);
    config.initial_backoff = Duration::from_millis(5);
    config
}

fn request() -> JsonRequest {
    JsonRequest {
        system: "be terse".to_owned(),
        user: "hello".to_owned(),
        schema: json!({ "type": "object" }),
        max_tokens: 1024,
    }
}

#[tokio::test]
async fn sends_the_documented_request_shape() {
    let mock = serve(vec![(200, vec![], answered(&json!({ "ok": true })))]).await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    let reply = client.call_json(&request()).await.expect("reply");
    assert!(matches!(reply, Reply::Answered { .. }));

    let seen = mock.seen.lock().expect("lock").clone();
    assert_eq!(seen.len(), 1);
    let sent = &seen[0];
    assert_eq!(sent.request_line, "POST /v1/messages HTTP/1.1");
    assert_eq!(sent.header("x-api-key"), Some("sk-test-key"));
    assert_eq!(sent.header("anthropic-version"), Some(API_VERSION));
    assert_eq!(sent.header("anthropic-beta"), Some(FALLBACK_BETA));
    assert_eq!(sent.body["model"], "claude-opus-5-5");
    assert_eq!(sent.body["max_tokens"], 1024);
    assert_eq!(sent.body["system"], "be terse");
    assert_eq!(
        sent.body["messages"],
        json!([{ "role": "user", "content": "hello" }])
    );
    assert_eq!(sent.body["output_config"]["effort"], "low");
    assert_eq!(sent.body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(
        sent.body["output_config"]["format"]["schema"],
        json!({ "type": "object" })
    );
    assert_eq!(sent.body["fallbacks"], "default");
    // Thinking is left to the model: Opus 5.5 rejects a disabled setting.
    assert!(sent.body.get("thinking").is_none());
}

#[tokio::test]
async fn verifying_access_calls_only_the_selected_model() {
    let mock = serve(vec![(
        200,
        vec![],
        json!({"type": "message", "stop_reason": "max_tokens"}).to_string(),
    )])
    .await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    client.verify_access().await.expect("verified");

    let requests = mock.seen.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].header("x-api-key"), Some("sk-test-key"));
    assert_eq!(requests[0].header("anthropic-beta"), None);
    assert_eq!(
        requests[0].body,
        json!({
            "model": "claude-opus-5-5",
            "max_tokens": 1,
            "messages": [{"role": "user", "content": "ping"}],
        })
    );
}

#[tokio::test]
async fn streams_the_existing_messages_dialect() {
    let mock = serve(vec![(
        200,
        vec![("content-type", "text/event-stream".into())],
        "event: message_stop\r\ndata: {\"type\":\"message_stop\"}\r\n\r\n".into(),
    )])
    .await;
    let client = Client::new(config(&mock.base_url, "fixture-model")).unwrap();
    let mut stream = client
        .stream(&ChatRequest {
            system: "fixture prompt",
            messages: &[json!({"role":"user","content":"hello"})],
            tools: &[],
            max_tokens: 1500,
        })
        .await
        .unwrap();
    assert_eq!(
        stream.next_event().await.unwrap(),
        Some(json!({"type":"message_stop"}))
    );
    assert!(stream.next_event().await.unwrap().is_none());
    let requests = mock.seen.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].header("accept"), Some("text/event-stream"));
    assert_eq!(
        requests[0].body,
        json!({
            "model": "fixture-model",
            "stream": true,
            "system": "fixture prompt",
            "messages": [{"role":"user","content":"hello"}],
            "tools": [],
            "max_tokens": 1500
        })
    );
}

#[tokio::test]
async fn a_model_without_the_fallback_gets_neither_the_field_nor_the_beta() {
    let mock = serve(vec![(200, vec![], answered(&json!({ "ok": true })))]).await;
    let client = Client::new(config(&mock.base_url, "claude-haiku-5-5")).expect("client");
    client.call_json(&request()).await.expect("reply");
    let sent = mock.seen.lock().expect("lock")[0].clone();
    assert!(sent.body.get("fallbacks").is_none());
    assert_eq!(sent.header("anthropic-beta"), None);
}

#[tokio::test]
async fn an_answer_parses_from_its_text_block_with_usage_and_serving_model() {
    let mock = serve(vec![(
        200,
        vec![],
        answered(&json!({ "verdict": "match" })),
    )])
    .await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    let reply = client.call_json(&request()).await.expect("reply");
    assert_eq!(
        reply,
        Reply::Answered {
            json: json!({ "verdict": "match" }),
            model: "claude-opus-5-5".to_owned(),
            usage: Usage {
                input_tokens: 812,
                output_tokens: 57
            },
        }
    );
}

#[tokio::test]
async fn a_refusal_is_typed_with_its_category_and_never_parsed() {
    let body = json!({
        "type": "message", "model": "claude-opus-5-5",
        "content": [{ "type": "text", "text": "not json at all" }],
        "stop_reason": "refusal",
        "stop_details": { "type": "refusal", "category": "cyber", "explanation": "x" },
        "usage": { "input_tokens": 10, "output_tokens": 1 },
    })
    .to_string();
    let mock = serve(vec![(200, vec![], body)]).await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    let reply = client.call_json(&request()).await.expect("reply");
    assert_eq!(
        reply,
        Reply::Refused {
            category: Some("cyber".to_owned()),
            usage: Usage {
                input_tokens: 10,
                output_tokens: 1
            },
        }
    );
}

#[tokio::test]
async fn a_truncated_answer_is_typed_and_never_parsed() {
    let body = json!({
        "type": "message", "model": "claude-opus-5-5",
        "content": [{ "type": "text", "text": "{\"verdict\": \"ma" }],
        "stop_reason": "max_tokens",
        "usage": { "input_tokens": 10, "output_tokens": 1024 },
    })
    .to_string();
    let mock = serve(vec![(200, vec![], body)]).await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    let reply = client.call_json(&request()).await.expect("reply");
    assert!(matches!(reply, Reply::Truncated { .. }));
}

#[tokio::test]
async fn an_overloaded_answer_is_retried_honouring_retry_after() {
    let overloaded =
        json!({ "type": "error", "error": { "type": "overloaded_error", "message": "busy" } })
            .to_string();
    let mock = serve(vec![
        (529, vec![("retry-after", "0".to_owned())], overloaded),
        (200, vec![], answered(&json!({ "ok": true }))),
    ])
    .await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    let reply = client.call_json(&request()).await.expect("reply");
    assert!(matches!(reply, Reply::Answered { .. }));
    assert_eq!(mock.seen.lock().expect("lock").len(), 2);
}

#[tokio::test]
async fn a_bad_request_is_not_retried_and_names_the_api_error_type() {
    let bad =
        json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "no" } })
            .to_string();
    let mock = serve(vec![
        (400, vec![], bad),
        (200, vec![], answered(&json!({}))),
    ])
    .await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    let error = client.call_json(&request()).await.expect_err("400");
    match error {
        CallError::Status { status, kind } => {
            assert_eq!(status, 400);
            assert_eq!(kind, "invalid_request_error");
        }
        other => panic!("expected a status error, got {other:?}"),
    }
    assert_eq!(mock.seen.lock().expect("lock").len(), 1);
}

#[tokio::test]
async fn retries_stop_at_the_budget() {
    let limited =
        json!({ "type": "error", "error": { "type": "rate_limit_error", "message": "slow" } })
            .to_string();
    let mock = serve(vec![
        (429, vec![], limited.clone()),
        (429, vec![], limited.clone()),
        (429, vec![], limited),
    ])
    .await;
    let client = Client::new(config(&mock.base_url, "claude-opus-5-5")).expect("client");
    let error = client.call_json(&request()).await.expect_err("429");
    assert!(matches!(error, CallError::Status { status: 429, .. }));
    // The first attempt and two retries.
    assert_eq!(mock.seen.lock().expect("lock").len(), 3);
}

#[test]
fn the_config_never_prints_its_key() {
    let printed = format!("{:?}", Config::new("sk-very-secret"));
    assert!(!printed.contains("sk-very-secret"), "{printed}");
    assert!(printed.contains("<redacted>"));
}
