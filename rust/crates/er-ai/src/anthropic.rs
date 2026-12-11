//! One Claude call that must answer in a JSON schema, over whichever provider
//! the deployment runs on.
//!
//! The request and the reply are the same on every provider; only the wire
//! differs. So this module owns the parts that are shared — the body, the
//! retry loop, and the reading of a reply — and a [`Transport`] owns the one
//! attempt on the wire:
//!
//! - [`Client::new`] — the first-party Messages API: `POST {base}/v1/messages`
//!   with `x-api-key` and `anthropic-version`. There is no official Rust SDK,
//!   so this is the documented HTTP shape.
//! - [`Client::with_transport`] — anything else. er-server's Amazon Bedrock
//!   transport (`InvokeModel`, signed by the pod's AWS identity) is the one in
//!   use; it lives there because `aws-sdk-*` may only be a dependency of
//!   er-server.
//!
//! The body follows the transport's [`Dialect`]. Both carry the schema in
//! `output_config.format` and the effort in `output_config.effort`. The
//! Messages body names the `model`, and on the models that accept it opts
//! into the server-side refusal fallback (`fallbacks: "default"`), so a policy
//! decline is retried on a fallback model inside the same call. A Bedrock
//! body names no model (it is in the path), carries
//! `anthropic_version: "bedrock-2023-05-31"`, and has no server-side fallback.
//!
//! Three outcomes are not answers, and each is typed rather than surfaced as a
//! parse failure, because the caller treats them differently:
//!
//! - [`Reply::Refused`] — `stop_reason: "refusal"`, HTTP 200. A safety
//!   classifier declined; the content is not an answer.
//! - [`Reply::Truncated`] — `stop_reason: "max_tokens"`. The JSON may be cut
//!   off mid-object; it is never parsed.
//! - [`Reply::Answered`] whose JSON the caller then rejects — that is the
//!   caller's allowlist, not this module's.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::streaming::{ChatRequest, EventReader, MessagesEvents, StartStream, StreamError};

/// The API version every Messages request names.
pub const API_VERSION: &str = "2026-10-21";

/// The version a Bedrock `InvokeModel` body names, in place of the header.
pub const BEDROCK_VERSION: &str = "bedrock-2023-05-31";

/// The beta that enables `fallbacks`.
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// The default model when an org has not chosen one.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// The public Anthropic API.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";

/// Models that accept the scalar `fallbacks: "default"` form. Sending it to
/// any other model is a 400, so it is opt-in by model rather than global.
const FALLBACK_MODELS: [&str; 5] = [
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
];

/// Whether `model` accepts the server-side refusal fallback.
pub fn supports_server_fallback(model: &str) -> bool {
    FALLBACK_MODELS.contains(&model)
}

/// How hard the model thinks. Sent as `output_config.effort`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
        }
    }
}

/// Where and as whom the client calls.
#[derive(Clone)]
pub struct Config {
    /// Read only by the Messages transport [`Client::new`] builds.
    pub api_key: String,
    /// `https://api.anthropic.com` unless a deployment routes elsewhere. Read
    /// only by the Messages transport [`Client::new`] builds.
    pub base_url: String,
    /// The model asked: a first-party id on the Messages API, an inference
    /// profile on Bedrock.
    pub model: String,
    /// `None` leaves the model's own default in place.
    pub effort: Option<Effort>,
    /// Retries after the first attempt, for the failures a transport calls
    /// transient (408/409/429/5xx and connection failures on the Messages API)
    /// — the official SDKs' default is two.
    pub max_retries: u32,
    /// The first backoff; each retry doubles it. A `retry-after` header wins.
    pub initial_backoff: Duration,
    pub timeout: Duration,
}

impl std::fmt::Debug for Config {
    // Hand-written so a `{:?}` of the config can never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("api_key", &"<redacted>")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("max_retries", &self.max_retries)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// The deployment defaults for `api_key`: the public API, the default
    /// model, two retries, a two-minute timeout.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.to_owned(),
            model: DEFAULT_MODEL.to_owned(),
            effort: None,
            max_retries: 2,
            initial_backoff: Duration::from_millis(500),
            timeout: Duration::from_secs(120),
        }
    }

    /// The same defaults for a transport that authenticates by its own means
    /// (a Bedrock transport signs with the process's AWS identity), so there
    /// is no key to hold.
    pub fn keyless(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            ..Self::new(String::new())
        }
    }
}

/// One request: a system prompt, one user turn, and the schema the answer
/// must satisfy.
#[derive(Debug, Clone)]
pub struct JsonRequest {
    pub system: String,
    pub user: String,
    pub schema: Value,
    pub max_tokens: u32,
}

/// Token counts as the API reports them, for metering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

/// How a call that reached the API ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// The model answered; `json` is its parsed text. `model` is the one that
    /// served the answer, which differs from the request's after a fallback.
    /// On Bedrock, which has no server-side fallback, it is the inference
    /// profile invoked, so a meter row says which provider served it.
    Answered {
        json: Value,
        model: String,
        usage: Usage,
    },
    /// A safety classifier declined (`stop_reason: "refusal"`).
    Refused {
        category: Option<String>,
        usage: Usage,
    },
    /// The answer hit `max_tokens` and may be cut off; it is not parsed.
    Truncated { usage: Usage },
}

/// Why a call produced no reply at all.
#[derive(Debug, thiserror::Error)]
pub enum CallError {
    /// The provider answered with a non-success status. `kind` is the
    /// provider's own error type (`invalid_request_error`, `rate_limit_error`,
    /// `ThrottlingException`, …).
    #[error("the model provider answered {status} ({kind})")]
    Status { status: u16, kind: String },
    /// The provider refused this deployment's access to the model: on Bedrock,
    /// an `AccessDeniedException`, or `Operation not allowed` before the
    /// account's model access is granted. Never retried — only an operator can
    /// fix it — and kept apart from [`CallError::Status`] so the refusal can
    /// say so instead of reading as an outage.
    #[error("{provider} refused this deployment's access to the model ({kind})")]
    AccessRefused {
        provider: &'static str,
        kind: String,
    },
    /// The request never completed: connection, TLS, timeout, or a request
    /// the transport could not build.
    #[error("calling {provider}")]
    Transport {
        provider: &'static str,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// A success status whose body is not a Messages response.
    #[error("reading the model's response")]
    Decode(#[source] serde_json::Error),
    /// A finished answer whose text is not JSON.
    #[error("the model's answer is not JSON")]
    AnswerNotJson(#[source] serde_json::Error),
}

/// Which body a transport's endpoint reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// `POST /v1/messages`: `model` in the body, the version and betas in
    /// headers, the server-side refusal fallback where the model takes it.
    Messages,
    /// Bedrock `InvokeModel`: the model is in the path, the version and any
    /// betas are in the body, and there is no server-side fallback.
    Bedrock,
}

/// What one attempt on the wire produced. A transport never retries; the
/// client's loop does, from the [`Failure`]'s class.
#[derive(Debug)]
pub enum Attempt {
    /// A success status, and its body.
    Answered(Vec<u8>),
    /// The provider answered with an error.
    Failed(Failure),
    /// The request never completed — connection, TLS, timeout. Retried.
    Unreachable(Box<dyn std::error::Error + Send + Sync>),
    /// The attempt broke in a way another attempt would repeat: a request
    /// that could not be built, a body that could not be read. Not retried.
    Broken(Box<dyn std::error::Error + Send + Sync>),
}

/// A provider's error answer, classified by the transport that read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub status: u16,
    /// The provider's own error type.
    pub kind: String,
    pub class: FailureClass,
    /// A wait the provider asked for (`retry-after`), honoured over the
    /// backoff.
    pub retry_after: Option<Duration>,
}

/// What the retry loop does with a [`Failure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    /// Worth another attempt: a rate limit, an overload, a model warming up.
    Transient,
    /// Will fail the same way again.
    Permanent,
    /// The provider refused this deployment's access to the model.
    AccessRefused,
}

/// The future [`Transport::send`] returns.
pub type SendFuture<'a> = Pin<Box<dyn Future<Output = Attempt> + Send + 'a>>;

/// One provider's wire. Request building, retries and reply classification
/// stay in [`Client`]; a transport only sends one attempt and says how it
/// went.
pub trait Transport: Send + Sync + std::fmt::Debug {
    /// The body shape the endpoint reads.
    fn dialect(&self) -> Dialect;

    /// The provider's name, for errors: `the Messages API`, `Amazon Bedrock`.
    fn provider(&self) -> &'static str;

    /// Send `body` once. `betas` are the betas the request opts into: a
    /// Messages transport sends them as `anthropic-beta`; a Bedrock body
    /// already carries them, in `anthropic_beta`.
    fn send<'a>(&'a self, body: &'a [u8], betas: &'a [&'static str]) -> SendFuture<'a>;

    /// Open a streamed conversation turn. The reader yields one complete provider event at a time.
    fn start_stream<'a>(&'a self, _body: &'a [u8]) -> StartStream<'a> {
        Box::pin(async { Err(StreamError::Unsupported) })
    }
}

#[derive(Deserialize)]
struct MessageResponse {
    #[serde(default)]
    model: String,
    #[serde(default)]
    content: Vec<ContentBlock>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    stop_details: Option<StopDetails>,
    #[serde(default)]
    usage: Usage,
}

#[derive(Deserialize)]
struct ContentBlock {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
struct StopDetails {
    #[serde(default)]
    category: Option<String>,
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(rename = "type")]
    kind: String,
}

/// The first-party Messages API over HTTP.
#[derive(Clone)]
struct MessagesTransport {
    http: reqwest::Client,
    url: String,
    api_key: String,
}

impl std::fmt::Debug for MessagesTransport {
    // Hand-written so a `{:?}` can never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessagesTransport")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl MessagesTransport {
    const PROVIDER: &'static str = "the Messages API";

    fn request(&self, body: Vec<u8>) -> reqwest::RequestBuilder {
        self.http
            .post(&self.url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
    }

    async fn attempt(&self, body: &[u8], betas: &[&'static str]) -> Attempt {
        let mut builder = self.request(body.to_vec());
        if !betas.is_empty() {
            builder = builder.header("anthropic-beta", betas.join(","));
        }
        let response = match builder.send().await {
            Ok(response) => response,
            Err(error) => return Attempt::Unreachable(Box::new(error)),
        };
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return match response.bytes().await {
                Ok(bytes) => Attempt::Answered(bytes.to_vec()),
                Err(error) => Attempt::Broken(Box::new(error)),
            };
        }
        let retry_after = retry_after_header(&response);
        let bytes = response.bytes().await.unwrap_or_default();
        let kind = serde_json::from_slice::<ErrorEnvelope>(&bytes)
            .map_or_else(|_| "unknown".to_owned(), |e| e.error.kind);
        Attempt::Failed(Failure {
            status,
            kind,
            class: if retryable(status) {
                FailureClass::Transient
            } else {
                FailureClass::Permanent
            },
            retry_after,
        })
    }
}

impl Transport for MessagesTransport {
    fn dialect(&self) -> Dialect {
        Dialect::Messages
    }

    fn provider(&self) -> &'static str {
        Self::PROVIDER
    }

    fn send<'a>(&'a self, body: &'a [u8], betas: &'a [&'static str]) -> SendFuture<'a> {
        Box::pin(self.attempt(body, betas))
    }

    fn start_stream<'a>(&'a self, body: &'a [u8]) -> StartStream<'a> {
        Box::pin(async move {
            let response = self
                .request(body.to_vec())
                .header(reqwest::header::ACCEPT, "text/event-stream")
                .send()
                .await
                .map_err(StreamError::transport)?;
            if !response.status().is_success() {
                return Err(StreamError::Refused(response.status().as_u16()));
            }
            Ok(Box::new(MessagesEvents::new(response)) as Box<dyn EventReader>)
        })
    }
}

/// A Claude client. Cheap to clone; holds one transport.
#[derive(Clone, Debug)]
pub struct Client {
    config: Config,
    transport: Arc<dyn Transport>,
}

impl Client {
    /// A client on the first-party Messages API, at `config.base_url` with
    /// `config.api_key`.
    pub fn new(config: Config) -> Result<Self, CallError> {
        let http = reqwest::Client::builder()
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| CallError::Transport {
                provider: MessagesTransport::PROVIDER,
                source: Box::new(e),
            })?;
        let transport = MessagesTransport {
            http,
            url: format!("{}/v1/messages", config.base_url.trim_end_matches('/')),
            api_key: config.api_key.clone(),
        };
        Ok(Self {
            config,
            transport: Arc::new(transport),
        })
    }

    /// A client on another provider's wire. `config.api_key` and
    /// `config.base_url` are not read; the transport authenticates and
    /// addresses itself.
    pub fn with_transport(config: Config, transport: Arc<dyn Transport>) -> Self {
        Self { config, transport }
    }

    pub fn model(&self) -> &str {
        &self.config.model
    }

    /// The provider's name, as errors say it.
    pub fn provider(&self) -> &'static str {
        self.transport.provider()
    }

    /// Open a conversation turn without structured output or provider-side fallback.
    pub async fn stream(
        &self,
        request: &ChatRequest<'_>,
    ) -> Result<Box<dyn EventReader>, StreamError> {
        let mut body = json!({
            "system": request.system,
            "messages": request.messages,
            "tools": request.tools,
            "max_tokens": request.max_tokens,
        });
        match self.transport.dialect() {
            Dialect::Messages => {
                body["model"] = json!(self.config.model);
                body["stream"] = json!(true);
            }
            Dialect::Bedrock => {
                body["anthropic_version"] = json!(BEDROCK_VERSION);
            }
        }
        let bytes = serde_json::to_vec(&body).map_err(StreamError::Decode)?;
        let mut attempt = 0;
        loop {
            match self.transport.start_stream(&bytes).await {
                Err(StreamError::Refused(status))
                    if retryable(status) && attempt < self.config.max_retries =>
                {
                    tokio::time::sleep(self.config.initial_backoff * 2u32.pow(attempt)).await;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    /// The betas the request opts into. None on Bedrock: the one beta this
    /// client uses is the server-side fallback's, which Bedrock does not have.
    fn betas(&self) -> Vec<&'static str> {
        if self.server_fallback() {
            vec![FALLBACK_BETA]
        } else {
            Vec::new()
        }
    }

    /// Whether the request opts into the server-side refusal fallback: only on
    /// the Messages API, and only for a model that takes it.
    fn server_fallback(&self) -> bool {
        self.transport.dialect() == Dialect::Messages
            && supports_server_fallback(&self.config.model)
    }

    /// The request body, separated from the send so its shape is testable.
    pub fn body(&self, request: &JsonRequest) -> Value {
        let mut output_config = json!({
            "format": { "type": "json_schema", "schema": request.schema },
        });
        if let Some(effort) = self.config.effort {
            output_config["effort"] = json!(effort.as_str());
        }
        let mut body = json!({
            "max_tokens": request.max_tokens,
            "system": request.system,
            "messages": [{ "role": "user", "content": request.user }],
            "output_config": output_config,
        });
        match self.transport.dialect() {
            Dialect::Messages => {
                body["model"] = json!(self.config.model);
                if self.server_fallback() {
                    body["fallbacks"] = json!("default");
                }
            }
            Dialect::Bedrock => {
                // The model is the path's; the version is the body's.
                body["anthropic_version"] = json!(BEDROCK_VERSION);
                let betas = self.betas();
                if !betas.is_empty() {
                    body["anthropic_beta"] = json!(betas);
                }
            }
        }
        body
    }

    /// Send `request`, retrying transient failures, and classify the reply.
    pub async fn call_json(&self, request: &JsonRequest) -> Result<Reply, CallError> {
        // A Bedrock body carries its betas; only a Messages request sends them
        // as a header.
        let betas = match self.transport.dialect() {
            Dialect::Messages => self.betas(),
            Dialect::Bedrock => Vec::new(),
        };
        let bytes = self.send(&self.body(request), &betas).await?;
        let mut parsed: MessageResponse =
            serde_json::from_slice(&bytes).map_err(CallError::Decode)?;
        if self.transport.dialect() == Dialect::Bedrock {
            // Name the inference profile actually invoked for usage records.
            parsed.model.clone_from(&self.config.model);
        }
        classify(parsed)
    }

    /// Verify that the configured credential can call this model. The one-token
    /// request checks access without a fallback or a structured-output requirement.
    pub async fn verify_access(&self) -> Result<(), CallError> {
        let mut body = json!({
            "max_tokens": 1,
            "messages": [{ "role": "user", "content": "ping" }],
        });
        match self.transport.dialect() {
            Dialect::Messages => body["model"] = json!(self.config.model),
            Dialect::Bedrock => body["anthropic_version"] = json!(BEDROCK_VERSION),
        }
        let bytes = self.send(&body, &[]).await?;
        serde_json::from_slice::<MessageResponse>(&bytes).map_err(CallError::Decode)?;
        Ok(())
    }

    async fn send(&self, body: &Value, betas: &[&'static str]) -> Result<Vec<u8>, CallError> {
        let body = serde_json::to_vec(body).map_err(CallError::Decode)?;
        let provider = self.transport.provider();
        let mut attempt = 0;
        loop {
            let retry_after = match self.transport.send(&body, betas).await {
                Attempt::Answered(bytes) => return Ok(bytes),
                Attempt::Failed(failure) => match failure.class {
                    FailureClass::AccessRefused => {
                        return Err(CallError::AccessRefused {
                            provider,
                            kind: failure.kind,
                        });
                    }
                    FailureClass::Transient if attempt < self.config.max_retries => {
                        failure.retry_after
                    }
                    FailureClass::Transient | FailureClass::Permanent => {
                        return Err(CallError::Status {
                            status: failure.status,
                            kind: failure.kind,
                        });
                    }
                },
                Attempt::Unreachable(source) => {
                    if attempt >= self.config.max_retries {
                        return Err(CallError::Transport { provider, source });
                    }
                    None
                }
                Attempt::Broken(source) => return Err(CallError::Transport { provider, source }),
            };
            let wait = retry_after.unwrap_or(self.config.initial_backoff * 2u32.pow(attempt));
            tokio::time::sleep(wait).await;
            attempt += 1;
        }
    }
}

/// 408, 409, 429 and every 5xx are retried, as the official SDKs do.
fn retryable(status: u16) -> bool {
    matches!(status, 408 | 409 | 429) || status >= 500
}

fn retry_after_header(response: &reqwest::Response) -> Option<Duration> {
    response
        .headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(|secs| Duration::from_secs(secs.min(60)))
}

fn classify(response: MessageResponse) -> Result<Reply, CallError> {
    let usage = response.usage;
    match response.stop_reason.as_deref() {
        Some("refusal") => Ok(Reply::Refused {
            category: response.stop_details.and_then(|d| d.category),
            usage,
        }),
        Some("max_tokens") => Ok(Reply::Truncated { usage }),
        _ => {
            // With `output_config.format` the answer is the text; thinking and
            // fallback blocks around it are not part of it.
            let text: String = response
                .content
                .iter()
                .filter(|block| block.kind == "text")
                .filter_map(|block| block.text.as_deref())
                .collect();
            let json = serde_json::from_str(&text).map_err(CallError::AnswerNotJson)?;
            Ok(Reply::Answered {
                json,
                model: response.model,
                usage,
            })
        }
    }
}
