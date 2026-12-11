//! Claude on Amazon Bedrock: `er-ai`'s transport over `InvokeModel` (#1812).
//!
//! `er-ai` builds the body and reads the reply; this sends one attempt. It
//! lives here rather than in `er-ai` because `aws-sdk-*` may only be a
//! dependency of er-server (`rust-conventions`), and it is built the way
//! every other AWS client here is: an explicit ring-backed HTTPS client, and
//! credentials from the default chain — which in a pod is EKS Pod Identity's
//! container provider. There is no key to hold, and locally there is no SSO
//! profile support either (the `sso` feature is off).
//!
//! The SDK's own retries are disabled. `er-ai`'s loop retries, from the class
//! [`er_ai::bedrock::failure`] gives each error, so a Bedrock call and a
//! Messages call back off by the same rules and count against the same
//! budget.
//!
//! The JSON body goes through as a blob, untouched: `InvokeModel` for an
//! Anthropic model reads the Messages body with `anthropic_version` in it and
//! the model in the path (`/model/<profile>/invoke`).

use std::sync::Arc;
use std::time::Duration;

use aws_sdk_bedrockruntime::config::http::HttpResponse;
use aws_sdk_bedrockruntime::error::{ProvideErrorMetadata as _, SdkError};
use aws_sdk_bedrockruntime::operation::invoke_model::InvokeModelError;
use aws_sdk_bedrockruntime::primitives::Blob;
use aws_sdk_bedrockruntime::primitives::event_stream::EventReceiver;
use aws_sdk_bedrockruntime::types::{ResponseStream, error::ResponseStreamError};
use er_ai::anthropic::{Attempt, Dialect, SendFuture, Transport};
use er_ai::streaming::{EventReader, NextEvent, StartStream, StreamError, decode_event};

/// The model when `ER_AI_BEDROCK_MODEL` is unset: the US cross-region
/// inference profile for Claude Opus 5.5. A cross-region profile is the only
/// way to reach the current Claude models on Bedrock, so a profile, not a
/// bare model id, is what gets invoked.
pub const DEFAULT_MODEL: &str = "us.anthropic.claude-opus-5-5";

/// One attempt's deadline, the Messages client's own.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Claude on Bedrock in one region, invoking one inference profile.
///
/// Cheap to clone: clones share one SDK client, built on the first call (the
/// credential chain is async, and most processes that hold one of these never
/// call it).
#[derive(Clone)]
pub struct Bedrock {
    region: String,
    model: String,
    client: Arc<tokio::sync::OnceCell<aws_sdk_bedrockruntime::Client>>,
}

impl PartialEq for Bedrock {
    fn eq(&self, other: &Self) -> bool {
        self.region == other.region && self.model == other.model
    }
}

impl Eq for Bedrock {}

impl std::fmt::Debug for Bedrock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bedrock")
            .field("region", &self.region)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl Bedrock {
    /// Bedrock in `region`, invoking `model`, on this process's AWS identity.
    #[must_use]
    pub fn new(region: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            region: region.into(),
            model: model.into(),
            client: Arc::new(tokio::sync::OnceCell::new()),
        }
    }

    /// The same, over an SDK client the caller built — the test seam: a
    /// test points one at a local mock of the runtime endpoint with fixed
    /// credentials, which the default chain would never give it.
    #[must_use]
    pub fn with_client(
        region: impl Into<String>,
        model: impl Into<String>,
        client: aws_sdk_bedrockruntime::Client,
    ) -> Self {
        Self {
            region: region.into(),
            model: model.into(),
            client: Arc::new(tokio::sync::OnceCell::new_with(Some(client))),
        }
    }

    #[must_use]
    pub fn region(&self) -> &str {
        &self.region
    }

    /// The inference profile invoked.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The same deployment invoking `model`, sharing the client.
    #[must_use]
    pub fn invoking(&self, model: &str) -> Self {
        Self {
            model: model.to_string(),
            ..self.clone()
        }
    }

    async fn client(&self) -> &aws_sdk_bedrockruntime::Client {
        self.client
            .get_or_init(|| async {
                // An explicit ring-backed HTTPS client: the SDK's default
                // resolves TLS to aws-lc-rs, whose -sys crate needs cmake in
                // the build image (see this crate's Cargo.toml).
                let https = aws_smithy_http_client::Builder::new()
                    .tls_provider(aws_smithy_http_client::tls::Provider::Rustls(
                        aws_smithy_http_client::tls::rustls_provider::CryptoMode::Ring,
                    ))
                    .build_https();
                let config = aws_config::defaults(aws_config::BehaviorVersion::latest())
                    .http_client(https)
                    .region(aws_config::Region::new(self.region.clone()))
                    .retry_config(aws_config::retry::RetryConfig::disabled())
                    .timeout_config(
                        aws_config::timeout::TimeoutConfig::builder()
                            .operation_attempt_timeout(TIMEOUT)
                            .build(),
                    )
                    .load()
                    .await;
                aws_sdk_bedrockruntime::Client::new(&config)
            })
            .await
    }

    async fn invoke(&self, body: &[u8]) -> Attempt {
        let sent = self
            .client()
            .await
            .invoke_model()
            .model_id(&self.model)
            .content_type("application/json")
            .accept("application/json")
            .body(Blob::new(body.to_vec()))
            .send()
            .await;
        match sent {
            Ok(output) => Attempt::Answered(output.body.into_inner()),
            Err(error) => attempt_of(error),
        }
    }
}

impl Transport for Bedrock {
    fn dialect(&self) -> Dialect {
        Dialect::Bedrock
    }

    fn provider(&self) -> &'static str {
        er_ai::bedrock::PROVIDER
    }

    fn send<'a>(&'a self, body: &'a [u8], _betas: &'a [&'static str]) -> SendFuture<'a> {
        // A Bedrock body already carries its betas (`anthropic_beta`).
        Box::pin(self.invoke(body))
    }

    fn start_stream<'a>(&'a self, body: &'a [u8]) -> StartStream<'a> {
        Box::pin(async move {
            let response = self
                .client()
                .await
                .invoke_model_with_response_stream()
                .model_id(&self.model)
                .content_type("application/json")
                .accept("application/json")
                .body(Blob::new(body.to_vec()))
                .send()
                .await
                .map_err(|error| {
                    if let Some(response) = error.raw_response() {
                        StreamError::Refused(response.status().as_u16())
                    } else {
                        StreamError::transport(error)
                    }
                })?;
            Ok(Box::new(BedrockEvents(response.body)) as Box<dyn EventReader>)
        })
    }
}

struct BedrockEvents(EventReceiver<ResponseStream, ResponseStreamError>);

impl EventReader for BedrockEvents {
    fn next_event(&mut self) -> NextEvent<'_> {
        Box::pin(async {
            while let Some(event) = self.0.recv().await.map_err(StreamError::transport)? {
                if let ResponseStream::Chunk(chunk) = event {
                    let bytes = chunk
                        .bytes
                        .ok_or(StreamError::Protocol("missing payload"))?;
                    return decode_event(bytes.as_ref()).map(Some);
                }
            }
            Ok(None)
        })
    }
}

/// An SDK error as the retry loop reads it.
fn attempt_of(error: SdkError<InvokeModelError, HttpResponse>) -> Attempt {
    match error {
        SdkError::ServiceError(context) => {
            let status = context.raw().status().as_u16();
            let err = context.err();
            let code = err.code().unwrap_or_default();
            let failure = er_ai::bedrock::failure(status, code, err.message().unwrap_or_default());
            // The message can name the calling role and the account, so it is
            // logged here, for an operator, and never carried into an error
            // a response or a job's failure text could show a tenant.
            tracing::warn!(
                status,
                code,
                class = ?failure.class,
                message = err.message().unwrap_or_default(),
                "Amazon Bedrock refused the call"
            );
            Attempt::Failed(failure)
        }
        // The request went out, or tried to, and nothing usable came back.
        SdkError::TimeoutError(_) | SdkError::DispatchFailure(_) | SdkError::ResponseError(_) => {
            Attempt::Unreachable(Box::new(error))
        }
        // The request could not be built — most often no credentials in the
        // chain, which another attempt would not find either.
        other => Attempt::Broken(Box::new(other)),
    }
}
