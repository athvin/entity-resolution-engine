//! One Anthropic Messages API call that must answer in a JSON schema.
//!
//! There is no official Rust SDK, so this is the documented HTTP shape:
//! `POST {base}/v1/messages` with `x-api-key` and `anthropic-version`, the
//! schema in `output_config.format`, and the effort in `output_config.effort`.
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
//!
//! On the models that accept it, the request opts into the server-side refusal
//! fallback (`fallbacks: "default"`), so a policy decline is retried on a
//! fallback model inside the same call before it reaches us as a refusal.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

/// The API version every request names.
pub const API_VERSION: &str = "2026-10-21";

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
    pub api_key: String,
    /// `https://api.anthropic.com` unless a deployment routes elsewhere.
    pub base_url: String,
    pub model: String,
    /// `None` leaves the model's own default in place.
    pub effort: Option<Effort>,
    /// Retries after the first attempt, for 408/409/429/5xx and connection
    /// failures — the official SDKs' default is two.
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
    /// The API answered with a non-success status. `kind` is the API's own
    /// error type (`invalid_request_error`, `rate_limit_error`, …).
    #[error("the Messages API answered {status} ({kind})")]
    Status { status: u16, kind: String },
    /// The request never completed: connection, TLS or timeout.
    #[error("calling the Messages API")]
    Transport(#[source] reqwest::Error),
    /// A success status whose body is not a Messages response.
    #[error("reading the Messages API response")]
    Decode(#[source] serde_json::Error),
    /// A finished answer whose text is not JSON.
    #[error("the model's answer is not JSON")]
    AnswerNotJson(#[source] serde_json::Error),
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

/// A Messages API client. Cheap to clone; holds one connection pool.
#[derive(Clone, Debug)]
pub struct Client {
    config: Config,
    http: reqwest::Client,
}

impl Client {
    pub fn new(config: Config) -> Result<Self, CallError> {
        let http = reqwest::Client::builder()
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(CallError::Transport)?;
        Ok(Self { config, http })
    }

    pub fn model(&self) -> &str {
        &self.config.model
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
            "model": self.config.model,
            "max_tokens": request.max_tokens,
            "system": request.system,
            "messages": [{ "role": "user", "content": request.user }],
            "output_config": output_config,
        });
        if supports_server_fallback(&self.config.model) {
            body["fallbacks"] = json!("default");
        }
        body
    }

    /// Send `request`, retrying transient failures, and classify the reply.
    pub async fn call_json(&self, request: &JsonRequest) -> Result<Reply, CallError> {
        let body = self.body(request);
        let url = format!("{}/v1/messages", self.config.base_url.trim_end_matches('/'));
        let mut attempt = 0;
        loop {
            let mut builder = self
                .http
                .post(&url)
                .header("x-api-key", &self.config.api_key)
                .header("anthropic-version", API_VERSION)
                .json(&body);
            if supports_server_fallback(&self.config.model) {
                builder = builder.header("anthropic-beta", FALLBACK_BETA);
            }
            let outcome = builder.send().await;
            let retry_after = match outcome {
                Ok(response) => {
                    let status = response.status().as_u16();
                    if (200..300).contains(&status) {
                        let bytes = response.bytes().await.map_err(CallError::Transport)?;
                        let parsed: MessageResponse =
                            serde_json::from_slice(&bytes).map_err(CallError::Decode)?;
                        return classify(parsed);
                    }
                    let header_wait = retry_after_header(&response);
                    let bytes = response.bytes().await.unwrap_or_default();
                    let kind = serde_json::from_slice::<ErrorEnvelope>(&bytes)
                        .map_or_else(|_| "unknown".to_owned(), |e| e.error.kind);
                    if !retryable(status) || attempt >= self.config.max_retries {
                        return Err(CallError::Status { status, kind });
                    }
                    header_wait
                }
                Err(error) => {
                    if attempt >= self.config.max_retries {
                        return Err(CallError::Transport(error));
                    }
                    None
                }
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
