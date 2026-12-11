//! The control plane's model calls.
//!
//! Every AI call the product makes without a person watching — a grey-zone
//! decision after a scheduled run, an API caller asking for a recommendation
//! with a tenant key — runs here, in er-server's process, rather than in the
//! web app. The decision and its reasons are recorded in the
//! `er-server-control-plane` skill's `ai-execution.md` (#1611).
//!
//! The layers:
//!
//! - [`anthropic`] — one Claude call with a JSON-schema answer: the request
//!   shape, retries, and the three ways a call can end without an answer (a
//!   refusal, a truncation, an unreadable body), each typed. The wire is a
//!   [`anthropic::Transport`]: the first-party Messages API here, Amazon
//!   Bedrock in er-server.
//! - [`bedrock`] — how a Bedrock `InvokeModel` error maps onto the retry
//!   semantics, shared so the mapping is tested without AWS.
//! - [`source_analysis`] — a source's key, change time, mapping and cleanup,
//!   from statistics and value shapes only (#1614).
//! - [`survivorship`] — a rule chain per golden attribute and a source trust
//!   order, from per-source field statistics only (#1617).
//! - [`adjudicate`] — the review-pair prompt, ported verbatim from the web
//!   app's `lib/adjudicate/propose.ts`, and the parser that turns the model's
//!   JSON back into a trusted recommendation.
//!
//! Nothing here decides anything on its own. A recommendation becomes a
//! decision only through er-server's existing `resolve_review` path, under
//! the dataset's policy, so it is audited exactly like a person's.

pub mod adjudicate;
pub mod anthropic;
pub mod ask;
pub mod bedrock;
pub mod config_assist;
pub mod enrich;
pub mod narrate;
pub mod source_analysis;
pub mod streaming;
pub mod survivorship;
