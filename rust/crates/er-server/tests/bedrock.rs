//! Claude on Amazon Bedrock (#1812), against a local mock of the Bedrock
//! runtime endpoint: the real SDK, the real SigV4 signing, the real
//! `InvokeModel` path — only the endpoint is local. No network leaves the
//! host, and no AWS credential is read: the client carries fixed fixture
//! credentials, which the default chain would never give a test.
//!
//! What this pins:
//!
//!   * **the request**: `POST /model/<profile>/invoke`, a SigV4
//!     `Authorization` header scoped to the region and the `bedrock` service,
//!     and the Messages body in Bedrock's dialect — `anthropic_version`, no
//!     `model`, `output_config` kept, no `fallbacks` and no beta;
//!   * **the reply**: classified as on the Messages API, and labelled with the
//!     profile invoked, which is what a meter row records;
//!   * **the retry semantics**: throttling, a model warming up and an outage
//!     are retried; a validation error is not; `AccessDenied`, and `Operation
//!     not allowed` before the account has model access, are a refusal of
//!     access, never retried.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_sdk_bedrockruntime::config::{Credentials, Region, retry::RetryConfig};
use aws_sdk_bedrockruntime::primitives::event_stream::{Header, HeaderValue, Message};
use base64::Engine as _;
use er_ai::anthropic::{CallError, Client, Config, Effort, JsonRequest, Reply, Usage};
use er_ai::streaming::{ChatRequest, RoundBuilder, RoundUpdate};
use er_server::ai_review::{self, Deployment};
use er_server::bedrock::Bedrock;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const PROFILE: &str = "us.anthropic.claude-opus-5-5";
const REGION: &str = "us-east-2";

/// One request as the mock received it.
#[derive(Debug, Clone)]
struct Seen {
    request_line: String,
    /// Header names lowercased.
    headers: Vec<(String, String)>,
    body: serde_json::Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// One canned answer: `(status, the error type header when an error, body)`.
type Canned = (u16, Option<&'static str>, String);
type CannedBody = (u16, Option<&'static str>, &'static str, Vec<u8>);

struct Mock {
    base_url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Mock {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("lock").clone()
    }
}

/// Serve `responses` in order, one per connection.
async fn serve(responses: Vec<Canned>) -> Mock {
    serve_bodies(
        responses
            .into_iter()
            .map(|(status, error, body)| (status, error, "application/json", body.into_bytes()))
            .collect(),
    )
    .await
}

async fn serve_bodies(responses: Vec<CannedBody>) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        for (status, error_type, content_type, body) in responses {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let request = read_request(&mut socket).await;
            log.lock().expect("lock").push(request);
            let mut head = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n",
                body.len()
            );
            if let Some(kind) = error_type {
                // How Bedrock names an error: the code, then the namespace.
                head.push_str("x-amzn-errortype: ");
                head.push_str(kind);
                head.push_str(":http://internal.amazon.com/coral/com.amazon.bedrock/\r\n");
            }
            head.push_str("\r\n");
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(&body).await;
            let _ = socket.shutdown().await;
        }
    });
    Mock {
        base_url: format!("http://{addr}"),
        seen,
    }
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> Seen {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = socket.read(&mut chunk).await.expect("read");
        assert!(n > 0, "connection closed before the headers ended");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    while buf.len() < header_end + length {
        let n = socket.read(&mut chunk).await.expect("read body");
        assert!(n > 0, "connection closed before the body ended");
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = serde_json::from_slice(&buf[header_end..header_end + length]).unwrap_or_default();
    Seen {
        request_line,
        headers,
        body,
    }
}

/// An `InvokeModel` success body: the Messages response, carrying `answer`.
fn answered(answer: &serde_json::Value) -> String {
    json!({
        "id": "msg_bdrk_test",
        "type": "message",
        "role": "assistant",
        "model": "claude-opus-5-5",
        "content": [
            { "type": "thinking", "thinking": "", "signature": "sig" },
            { "type": "text", "text": answer.to_string() },
        ],
        "stop_reason": "end_turn",
        "stop_details": null,
        "usage": { "input_tokens": 812, "output_tokens": 57 },
    })
    .to_string()
}

fn error(message: &str) -> String {
    json!({ "message": message }).to_string()
}

/// Bedrock at the mock, signing with fixture credentials.
fn bedrock(mock: &Mock) -> Bedrock {
    let http = aws_smithy_http_client::Builder::new()
        .tls_provider(aws_smithy_http_client::tls::Provider::Rustls(
            aws_smithy_http_client::tls::rustls_provider::CryptoMode::Ring,
        ))
        .build_https();
    let config = aws_sdk_bedrockruntime::config::Builder::new()
        .behavior_version_latest()
        .region(Region::new(REGION))
        .endpoint_url(&mock.base_url)
        .retry_config(RetryConfig::disabled())
        .http_client(http)
        .credentials_provider(Credentials::new(
            "AKIDFIXTURE",
            "fixture-secret",
            None,
            None,
            "test",
        ))
        .build();
    Bedrock::with_client(
        REGION,
        PROFILE,
        aws_sdk_bedrockruntime::Client::from_conf(config),
    )
}

/// A client with a short backoff, so the retry cases are quick.
fn client(mock: &Mock) -> Client {
    let mut config = Config::keyless(PROFILE);
    config.effort = Some(Effort::Low);
    config.initial_backoff = Duration::from_millis(5);
    Client::with_transport(config, Arc::new(bedrock(mock)))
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
async fn invoke_model_is_signed_and_carries_the_bedrock_body() {
    let mock = serve(vec![(200, None, answered(&json!({ "ok": true })))]).await;
    // Through the same constructor every handler and the adjudicate pod use.
    let deployment = Deployment::Bedrock(bedrock(&mock));
    let model = deployment.model_for(Some("claude-sonnet-5-5"));
    assert_eq!(model, PROFILE, "Bedrock invokes the deployment's profile");
    let client = ai_review::client(&deployment, &model).expect("client");
    let reply = client.call_json(&request()).await.expect("reply");
    assert_eq!(
        reply,
        Reply::Answered {
            json: json!({ "ok": true }),
            // The profile invoked, not the bare id the body carries: the
            // meter row says the call went to Bedrock.
            model: PROFILE.to_owned(),
            usage: Usage {
                input_tokens: 812,
                output_tokens: 57
            },
        }
    );

    let seen = mock.seen();
    assert_eq!(seen.len(), 1);
    let sent = &seen[0];
    assert_eq!(
        sent.request_line,
        format!("POST /model/{PROFILE}/invoke HTTP/1.1")
    );
    let authorization = sent.header("authorization").expect("a signed request");
    assert!(
        authorization.starts_with("AWS4-HMAC-SHA256 Credential=AKIDFIXTURE/"),
        "{authorization}"
    );
    assert!(
        authorization.contains(&format!("/{REGION}/bedrock/aws4_request")),
        "scoped to the region and the service: {authorization}"
    );
    assert!(authorization.contains("Signature="), "{authorization}");
    assert!(sent.header("x-amz-date").is_some());
    assert_eq!(sent.header("content-type"), Some("application/json"));
    // No first-party credential or header rides along.
    assert_eq!(sent.header("x-api-key"), None);
    assert_eq!(sent.header("anthropic-version"), None);
    assert_eq!(sent.header("anthropic-beta"), None);

    let body = &sent.body;
    assert_eq!(body["anthropic_version"], "bedrock-2023-05-31");
    assert!(
        body.get("model").is_none(),
        "the model is in the path: {body}"
    );
    assert!(
        body.get("fallbacks").is_none(),
        "no server-side fallback: {body}"
    );
    assert!(body.get("anthropic_beta").is_none(), "{body}");
    assert_eq!(body["output_config"]["effort"], "low");
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(
        body["output_config"]["format"]["schema"],
        json!({ "type": "object" })
    );
    assert_eq!(body["max_tokens"], 1024);
    assert_eq!(body["system"], "be terse");
    assert_eq!(
        body["messages"],
        json!([{ "role": "user", "content": "hello" }])
    );
}

#[tokio::test]
async fn verifying_access_uses_the_signed_inference_profile() {
    let mock = serve(vec![(200, None, answered(&json!({ "ok": true })))]).await;
    let deployment = Deployment::Bedrock(bedrock(&mock));
    let client = ai_review::client(&deployment, &deployment.model_for(None)).unwrap();
    client.verify_access().await.unwrap();
    let requests = mock.seen();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].request_line,
        format!("POST /model/{PROFILE}/invoke HTTP/1.1")
    );
    assert!(
        requests[0]
            .header("authorization")
            .unwrap()
            .starts_with("AWS4-HMAC-SHA256 Credential=AKIDFIXTURE/")
    );
    assert_eq!(requests[0].header("x-api-key"), None);
    assert_eq!(
        requests[0].body,
        json!({
            "anthropic_version": "bedrock-2023-05-31",
            "max_tokens": 1,
            "messages": [{"role": "user", "content": "ping"}]
        })
    );
}

#[tokio::test]
async fn a_signed_bedrock_stream_yields_claude_events() {
    let mut body = Vec::new();
    for event in [
        json!({"type":"message_start","message":{"model":"claude","usage":{"input_tokens":11}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"fixture response"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}),
        json!({"type":"message_stop"}),
    ] {
        let payload =
            json!({"bytes":base64::engine::general_purpose::STANDARD.encode(event.to_string())});
        let message = Message::new(payload.to_string().into_bytes())
            .add_header(Header::new(
                ":message-type",
                HeaderValue::String("event".into()),
            ))
            .add_header(Header::new(
                ":event-type",
                HeaderValue::String("chunk".into()),
            ))
            .add_header(Header::new(
                ":content-type",
                HeaderValue::String("application/json".into()),
            ));
        aws_smithy_eventstream::frame::write_message_to(&message, &mut body).unwrap();
    }
    let mock = serve_bodies(vec![(
        200,
        None,
        "application/vnd.amazon.eventstream",
        body,
    )])
    .await;
    let client = client(&mock);
    let mut stream = client
        .stream(&ChatRequest {
            system: "fixture prompt",
            messages: &[json!({"role":"user","content":"hello"})],
            tools: &[],
            max_tokens: 1500,
        })
        .await
        .unwrap();
    let mut round = RoundBuilder::default();
    let mut response = String::new();
    while let Some(event) = stream.next_event().await.unwrap() {
        if let RoundUpdate::Text(text) = round.push(&event).unwrap() {
            response.push_str(&text);
        }
    }
    assert_eq!(response, "fixture response");
    assert_eq!(
        round.finish().unwrap().usage,
        Usage {
            input_tokens: 11,
            output_tokens: 3
        }
    );
    let requests = mock.seen();
    assert_eq!(
        requests[0].request_line,
        format!("POST /model/{PROFILE}/invoke-with-response-stream HTTP/1.1")
    );
    assert!(
        requests[0]
            .header("authorization")
            .unwrap()
            .starts_with("AWS4-HMAC-SHA256 Credential=AKIDFIXTURE/")
    );
    assert_eq!(requests[0].body["anthropic_version"], "bedrock-2023-05-31");
    assert!(requests[0].body.get("model").is_none());
    assert_eq!(requests[0].header("x-api-key"), None);
}

#[tokio::test]
async fn a_refusal_and_a_truncation_are_typed_as_on_the_messages_api() {
    let refused = json!({
        "type": "message", "model": "claude-opus-5-5",
        "content": [{ "type": "text", "text": "not json" }],
        "stop_reason": "refusal",
        "stop_details": { "type": "refusal", "category": "cyber" },
        "usage": { "input_tokens": 10, "output_tokens": 1 },
    })
    .to_string();
    let truncated = json!({
        "type": "message", "model": "claude-opus-5-5",
        "content": [{ "type": "text", "text": "{\"ok\": tr" }],
        "stop_reason": "max_tokens",
        "usage": { "input_tokens": 10, "output_tokens": 1024 },
    })
    .to_string();
    let mock = serve(vec![(200, None, refused), (200, None, truncated)]).await;
    let client = client(&mock);
    assert_eq!(
        client.call_json(&request()).await.expect("reply"),
        Reply::Refused {
            category: Some("cyber".to_owned()),
            usage: Usage {
                input_tokens: 10,
                output_tokens: 1
            },
        }
    );
    assert!(matches!(
        client.call_json(&request()).await.expect("reply"),
        Reply::Truncated { .. }
    ));
}

#[tokio::test]
async fn throttling_a_model_warming_up_and_an_outage_are_retried() {
    let mock = serve(vec![
        (429, Some("ThrottlingException"), error("Too many requests")),
        (
            429,
            Some("ModelNotReadyException"),
            error("Model is not ready"),
        ),
        (200, None, answered(&json!({ "ok": true }))),
    ])
    .await;
    let reply = client(&mock).call_json(&request()).await.expect("reply");
    assert!(matches!(reply, Reply::Answered { .. }));
    assert_eq!(mock.seen().len(), 3);

    let mock = serve(vec![
        (
            503,
            Some("ServiceUnavailableException"),
            error("unavailable"),
        ),
        (200, None, answered(&json!({ "ok": true }))),
    ])
    .await;
    client(&mock).call_json(&request()).await.expect("reply");
    assert_eq!(mock.seen().len(), 2);
}

#[tokio::test]
async fn retries_stop_at_the_budget() {
    let throttled = || (429, Some("ThrottlingException"), error("Too many requests"));
    let mock = serve(vec![throttled(), throttled(), throttled()]).await;
    let failure = client(&mock).call_json(&request()).await.expect_err("429");
    match failure {
        CallError::Status { status, kind } => {
            assert_eq!(status, 429);
            assert_eq!(kind, "ThrottlingException");
        }
        other => panic!("expected a status error, got {other:?}"),
    }
    // The first attempt and two retries, and no SDK retry under them.
    assert_eq!(mock.seen().len(), 3);
}

#[tokio::test]
async fn a_validation_error_is_not_retried() {
    let mock = serve(vec![
        (
            400,
            Some("ValidationException"),
            error("max_tokens: too large"),
        ),
        (200, None, answered(&json!({ "ok": true }))),
    ])
    .await;
    let failure = client(&mock).call_json(&request()).await.expect_err("400");
    assert!(
        matches!(&failure, CallError::Status { status: 400, kind } if kind == "ValidationException"),
        "{failure:?}"
    );
    assert_eq!(mock.seen().len(), 1);
}

#[tokio::test]
async fn access_denied_and_no_model_access_are_refusals_never_retried() {
    for (status, kind, message) in [
        (
            403,
            "AccessDeniedException",
            "User: arn:aws:sts::000000000000:assumed-role/x is not authorized to perform: \
             bedrock:InvokeModel",
        ),
        // What `bedrock.tf` records before the account owner accepts the terms.
        (400, "ValidationException", "Operation not allowed"),
    ] {
        let mock = serve(vec![
            (status, Some(kind), error(message)),
            (200, None, answered(&json!({ "ok": true }))),
        ])
        .await;
        let failure = client(&mock)
            .call_json(&request())
            .await
            .expect_err("refused");
        match &failure {
            CallError::AccessRefused { provider, kind: k } => {
                assert_eq!(*provider, "Amazon Bedrock");
                assert_eq!(k, kind);
            }
            other => panic!("expected a refusal of access for {kind}, got {other:?}"),
        }
        // The provider's message — which names a role and an account — is
        // never part of the error a response or a job could carry.
        assert!(!failure.to_string().contains("arn:aws"), "{failure}");
        assert_eq!(mock.seen().len(), 1, "{kind} must not be retried");
    }
}

#[tokio::test]
async fn an_unreachable_endpoint_is_retried_then_reported() {
    // Bind, then drop: nothing listens on the port.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let base_url = format!("http://{}", listener.local_addr().expect("addr"));
    drop(listener);
    let mock = Mock {
        base_url,
        seen: Arc::new(Mutex::new(Vec::new())),
    };
    let failure = client(&mock)
        .call_json(&request())
        .await
        .expect_err("nothing listening");
    assert!(
        matches!(
            failure,
            CallError::Transport {
                provider: "Amazon Bedrock",
                ..
            }
        ),
        "{failure:?}"
    );
}
