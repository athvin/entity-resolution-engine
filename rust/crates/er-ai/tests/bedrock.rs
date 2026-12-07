//! The Bedrock dialect and the retry loop, through a scripted transport.
//!
//! The real Bedrock transport — `InvokeModel`, SigV4, the `/model/<profile>/invoke`
//! path — is er-server's, and its tests run it against a local mock of the
//! runtime endpoint. These pin the half that is shared: the body a Bedrock
//! transport is handed, how each `InvokeModel` error is classed, and what the
//! loop does with each class.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use er_ai::anthropic::{
    Attempt, BEDROCK_VERSION, CallError, Client, Config, Dialect, Effort, FailureClass,
    JsonRequest, Reply, SendFuture, Transport, Usage,
};
use er_ai::bedrock;
use serde_json::{Value, json};

use crate::mock::answered;

/// A transport that answers from a script and records what it was sent.
#[derive(Debug)]
struct Scripted {
    dialect: Dialect,
    script: Mutex<VecDeque<Attempt>>,
    sent: Mutex<Vec<(Value, Vec<&'static str>)>>,
}

impl Scripted {
    fn new(dialect: Dialect, script: Vec<Attempt>) -> Arc<Self> {
        Arc::new(Self {
            dialect,
            script: Mutex::new(script.into()),
            sent: Mutex::new(Vec::new()),
        })
    }

    fn sent(&self) -> Vec<(Value, Vec<&'static str>)> {
        self.sent.lock().expect("lock").clone()
    }
}

impl Transport for Scripted {
    fn dialect(&self) -> Dialect {
        self.dialect
    }

    fn provider(&self) -> &'static str {
        bedrock::PROVIDER
    }

    fn send<'a>(&'a self, body: &'a [u8], betas: &'a [&'static str]) -> SendFuture<'a> {
        let body: Value = serde_json::from_slice(body).expect("the body is JSON");
        self.sent.lock().expect("lock").push((body, betas.to_vec()));
        let next = self
            .script
            .lock()
            .expect("lock")
            .pop_front()
            .expect("the script ran out: the loop sent more attempts than expected");
        Box::pin(async move { next })
    }
}

const PROFILE: &str = "us.anthropic.claude-opus-5-5";

fn client(transport: Arc<Scripted>) -> Client {
    let mut config = Config::keyless(PROFILE);
    config.effort = Some(Effort::Low);
    config.initial_backoff = Duration::from_millis(5);
    Client::with_transport(config, transport)
}

fn request() -> JsonRequest {
    JsonRequest {
        system: "be terse".to_owned(),
        user: "hello".to_owned(),
        schema: json!({ "type": "object" }),
        max_tokens: 1024,
    }
}

fn ok() -> Attempt {
    Attempt::Answered(answered(&json!({ "ok": true })).into_bytes())
}

fn failed(status: u16, code: &str, message: &str) -> Attempt {
    Attempt::Failed(bedrock::failure(status, code, message))
}

#[tokio::test]
async fn a_bedrock_body_names_no_model_carries_its_version_and_has_no_fallback() {
    let transport = Scripted::new(Dialect::Bedrock, vec![ok()]);
    // Opus 5.5 takes the server-side fallback on the Messages API, so this is
    // the model that would carry `fallbacks` and its beta if the dialect were
    // ignored.
    let reply = client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect("reply");
    assert!(matches!(reply, Reply::Answered { .. }));

    let sent = transport.sent();
    assert_eq!(sent.len(), 1);
    let (body, betas) = &sent[0];
    assert_eq!(body["anthropic_version"], BEDROCK_VERSION);
    assert!(
        body.get("model").is_none(),
        "the model is in the path: {body}"
    );
    assert!(
        body.get("fallbacks").is_none(),
        "Bedrock has no server-side fallback: {body}"
    );
    assert!(
        body.get("anthropic_beta").is_none(),
        "no beta is asked for: {body}"
    );
    assert!(betas.is_empty(), "no beta header either: {betas:?}");
    assert_eq!(body["max_tokens"], 1024);
    assert_eq!(body["system"], "be terse");
    assert_eq!(
        body["messages"],
        json!([{ "role": "user", "content": "hello" }])
    );
    assert_eq!(body["output_config"]["effort"], "low");
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(
        body["output_config"]["format"]["schema"],
        json!({ "type": "object" })
    );
    assert!(body.get("thinking").is_none());
}

#[tokio::test]
async fn a_bedrock_answer_is_labelled_with_the_profile_invoked() {
    // The mock body says `claude-opus-5-5`; the meter must say Bedrock.
    let transport = Scripted::new(Dialect::Bedrock, vec![ok()]);
    let reply = client(transport)
        .call_json(&request())
        .await
        .expect("reply");
    assert_eq!(
        reply,
        Reply::Answered {
            json: json!({ "ok": true }),
            model: PROFILE.to_owned(),
            usage: Usage {
                input_tokens: 812,
                output_tokens: 57
            },
        }
    );
}

#[tokio::test]
async fn throttling_a_model_warming_up_and_an_outage_are_retried() {
    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![
            failed(429, "ThrottlingException", "Too many requests"),
            failed(429, "ModelNotReadyException", "warming up"),
            ok(),
        ],
    );
    let reply = client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect("reply");
    assert!(matches!(reply, Reply::Answered { .. }));
    assert_eq!(transport.sent().len(), 3);

    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![failed(503, "ServiceUnavailableException", "down"), ok()],
    );
    client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect("reply");
    assert_eq!(transport.sent().len(), 2);
}

#[tokio::test]
async fn retries_stop_at_the_budget_and_name_the_code() {
    let throttled = || failed(429, "ThrottlingException", "slow down");
    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![throttled(), throttled(), throttled()],
    );
    let error = client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect_err("429");
    match error {
        CallError::Status { status, kind } => {
            assert_eq!(status, 429);
            assert_eq!(kind, "ThrottlingException");
        }
        other => panic!("expected a status error, got {other:?}"),
    }
    // The first attempt and two retries.
    assert_eq!(transport.sent().len(), 3);
}

#[tokio::test]
async fn a_validation_error_is_not_retried() {
    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![
            failed(400, "ValidationException", "max_tokens: too large"),
            ok(),
        ],
    );
    let error = client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect_err("400");
    assert!(
        matches!(&error, CallError::Status { status: 400, kind } if kind == "ValidationException"),
        "{error:?}"
    );
    assert_eq!(transport.sent().len(), 1);
}

#[tokio::test]
async fn access_denied_is_a_refusal_of_access_and_is_not_retried() {
    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![
            failed(
                403,
                "AccessDeniedException",
                "not authorized to perform bedrock:InvokeModel",
            ),
            ok(),
        ],
    );
    let error = client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect_err("403");
    match &error {
        CallError::AccessRefused { provider, kind } => {
            assert_eq!(*provider, "Amazon Bedrock");
            assert_eq!(kind, "AccessDeniedException");
        }
        other => panic!("expected a refusal of access, got {other:?}"),
    }
    assert_eq!(
        error.to_string(),
        "Amazon Bedrock refused this deployment's access to the model (AccessDeniedException)"
    );
    assert_eq!(transport.sent().len(), 1);
}

#[tokio::test]
async fn no_model_access_yet_is_a_refusal_of_access_not_a_bad_request() {
    // What `bedrock.tf` records the account answering before the owner has
    // accepted Anthropic's terms.
    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![
            failed(400, "ValidationException", "Operation not allowed"),
            ok(),
        ],
    );
    let error = client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect_err("not allowed");
    assert!(
        matches!(&error, CallError::AccessRefused { kind, .. } if kind == "ValidationException"),
        "{error:?}"
    );
    assert_eq!(transport.sent().len(), 1);
}

#[tokio::test]
async fn a_broken_attempt_is_not_retried_and_an_unreachable_one_is() {
    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![Attempt::Broken("no credentials in the chain".into()), ok()],
    );
    let error = client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect_err("broken");
    assert!(
        matches!(
            error,
            CallError::Transport {
                provider: "Amazon Bedrock",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(transport.sent().len(), 1);

    let transport = Scripted::new(
        Dialect::Bedrock,
        vec![Attempt::Unreachable("connection reset".into()), ok()],
    );
    client(Arc::clone(&transport))
        .call_json(&request())
        .await
        .expect("retried");
    assert_eq!(transport.sent().len(), 2);
}

#[test]
fn every_documented_code_has_its_class() {
    let cases = [
        (429, "ThrottlingException", "", FailureClass::Transient),
        (429, "ModelNotReadyException", "", FailureClass::Transient),
        (
            503,
            "ServiceUnavailableException",
            "",
            FailureClass::Transient,
        ),
        (500, "InternalServerException", "", FailureClass::Transient),
        (408, "ModelTimeoutException", "", FailureClass::Transient),
        (
            403,
            "AccessDeniedException",
            "",
            FailureClass::AccessRefused,
        ),
        (
            400,
            "ValidationException",
            "messages: bad",
            FailureClass::Permanent,
        ),
        (
            400,
            "ValidationException",
            "Operation not allowed",
            FailureClass::AccessRefused,
        ),
        (
            404,
            "ResourceNotFoundException",
            "Model use case details have not been submitted for this account.",
            FailureClass::AccessRefused,
        ),
        (
            404,
            "ResourceNotFoundException",
            "no such profile",
            FailureClass::Permanent,
        ),
        // What AWS answered this account's use-case form (#1818).
        (
            400,
            "ValidationException",
            "Your account is not authorized to perform this action. Please create a support case",
            FailureClass::AccessRefused,
        ),
        (
            400,
            "ServiceQuotaExceededException",
            "",
            FailureClass::Permanent,
        ),
        (424, "ModelErrorException", "", FailureClass::Permanent),
        // Unknown codes fall back to the status.
        (502, "SomethingNew", "", FailureClass::Transient),
        (418, "SomethingNew", "", FailureClass::Permanent),
    ];
    for (status, code, message, class) in cases {
        assert_eq!(
            bedrock::failure(status, code, message).class,
            class,
            "{status} {code} {message:?}"
        );
    }
    assert_eq!(bedrock::failure(500, "", "").kind, "unknown");
}
