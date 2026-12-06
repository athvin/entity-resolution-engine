//! One interactive call, read as an answer or an abstention.
//!
//! Shared by the operations that run inside a request rather than a job — the
//! config studio's assistants (#1717), the profile narrative and enrichment
//! (#1718). Each builds its own [`JsonRequest`] and reads its own answer; what
//! they share is that a refusal and a truncation are abstentions, never a
//! guess, and that both carry the usage the caller meters.

use serde_json::Value;

use crate::anthropic::{CallError, Client, JsonRequest, Reply, Usage};

/// What one call produced. Both arms carry the usage.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Answered {
        json: Value,
        model: String,
        usage: Usage,
    },
    /// Refused or truncated: no answer, and never a guess.
    Abstained { why: &'static str, usage: Usage },
}

/// Ask once.
///
/// # Errors
/// The call itself failed.
pub async fn ask(client: &Client, request: &JsonRequest) -> Result<Outcome, CallError> {
    Ok(match client.call_json(request).await? {
        Reply::Answered { json, model, usage } => Outcome::Answered { json, model, usage },
        Reply::Refused { usage, .. } => Outcome::Abstained {
            why: "refused",
            usage,
        },
        Reply::Truncated { usage } => Outcome::Abstained {
            why: "truncated",
            usage,
        },
    })
}
