//! How an Amazon Bedrock `InvokeModel` error maps onto the client's retry
//! semantics.
//!
//! The transport itself lives in er-server, the one crate allowed an
//! `aws-sdk-*` dependency. The mapping lives here so it is shared, and so it
//! is tested without AWS: a transport hands over the HTTP status, the error
//! code (`ThrottlingException`, …) and the message, and gets back the
//! [`Failure`] the retry loop acts on.
//!
//! The codes and statuses are the `InvokeModel` API reference's:
//!
//! | Code | Status | Class |
//! |---|---|---|
//! | `ThrottlingException` | 429 | transient |
//! | `ModelNotReadyException` | 429 | transient |
//! | `ServiceUnavailableException` | 503 | transient |
//! | `InternalServerException` | 500 | transient |
//! | `ModelTimeoutException` | 408 | transient |
//! | `AccessDeniedException` | 403 | access refused |
//! | `ValidationException` | 400 | permanent — unless the account has no model access yet |
//! | `ResourceNotFoundException` | 404 | permanent — unless the account has no model access yet |
//! | `ServiceQuotaExceededException` | 400 | permanent |
//! | `ModelErrorException` | 424 | permanent |
//!
//! **An account without model access does not always say `AccessDenied`.**
//! Before the account's Anthropic use-case form and agreement are in place,
//! Bedrock answers a `ValidationException` whose message is `Operation not
//! allowed` (the case `bedrock.tf` records), or a `ResourceNotFoundException`
//! about use-case details not having been submitted, and an account AWS has
//! not enabled answers a `ValidationException` that it "is not authorized to
//! perform this action" (#1818). All are the same operator-only fix as an
//! `AccessDenied`, so all are classed with it rather than as a bad request:
//! never retried, and named as a refusal of access.

use crate::anthropic::{Failure, FailureClass};

/// The provider's name, as errors say it.
pub const PROVIDER: &str = "Amazon Bedrock";

/// What one `InvokeModel` error means for the retry loop.
pub fn failure(status: u16, code: &str, message: &str) -> Failure {
    Failure {
        status,
        kind: if code.is_empty() {
            "unknown".to_owned()
        } else {
            code.to_owned()
        },
        class: class(status, code, message),
        retry_after: None,
    }
}

fn class(status: u16, code: &str, message: &str) -> FailureClass {
    if code == "AccessDeniedException" || access_not_granted(message) {
        return FailureClass::AccessRefused;
    }
    match code {
        "ThrottlingException"
        | "ModelNotReadyException"
        | "ServiceUnavailableException"
        | "InternalServerException"
        | "ModelTimeoutException" => FailureClass::Transient,
        "ValidationException"
        | "ResourceNotFoundException"
        | "ServiceQuotaExceededException"
        | "ModelErrorException" => FailureClass::Permanent,
        // A code this table does not know: the status decides, as it does on
        // the Messages API.
        _ if matches!(status, 408 | 429) || status >= 500 => FailureClass::Transient,
        _ => FailureClass::Permanent,
    }
}

/// Whether `message` is Bedrock saying the account has not been given the
/// model yet, whatever code it arrived under.
fn access_not_granted(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("operation not allowed")
        || message.contains("use case details")
        || message.contains("don't have access to the model")
        || message.contains("not authorized to perform")
}
