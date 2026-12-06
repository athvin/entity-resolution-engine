//! Unattended AI review (#1613): a dataset's grey band judged by a model after
//! a run, inside the dataset's `review.ai` policy and the org's AI switch.
//!
//! Where it runs, and why there, is the decision record in the
//! `er-server-control-plane` skill's `ai-execution.md` (#1611). The job kind is
//! `ai_review`, three tasks:
//!
//! 1. **`prepare`** (control) — the org's switch, the dataset's published
//!    policy, whether this deployment holds a model key, and the dataset's
//!    cursor. AI off or the policy off is a skip, not a failure: nothing was
//!    asked of the job. A deployment with no key FAILS, naming the variable,
//!    because that is a misconfiguration only an operator can fix.
//! 2. **`adjudicate`** (pod) — reads the open grey-band pairs after the cursor
//!    and both records of each from the lake, and asks the model about each
//!    through [`er_ai::adjudicate`]. The key reaches the pod per attempt over
//!    the attempt channel (the Salesforce-credential precedent), never through
//!    the task template, which by design carries no secret.
//! 3. **`settle`** (control) — re-reads the switch (off now means nothing is
//!    acted on), applies the policy to every answer, stages each decision as
//!    the same `resolve_review` action a steward stages, under the actor
//!    `ai:<model>`, records every judgement and meters every call, writes the
//!    audit log, and enqueues the `apply_corrections` that applies them.
//!
//! Nothing here resolves anything itself. A decision is a staged steward
//! action like any other: it is applied by the correction pass, writes the
//! same always/never assertion a person's would, and is undone the way a
//! person's is.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use er_config::AiReviewMode;

/// The job kind.
pub const KIND: &str = "ai_review";

/// The metered use, as `ai_usage_records.purpose` names it.
pub const PURPOSE: &str = "review_adjudicate";

/// Every actor a model acts as starts with this. Training excludes the labels
/// such an actor's decisions imply (`pair_labels.origin = 'llm'`): a model must
/// not be trained on a model's verdicts.
pub const ACTOR_PREFIX: &str = "ai:";

/// The actor a decision is staged and audited as: `ai:<model>`.
#[must_use]
pub fn actor(model: &str) -> String {
    format!("{ACTOR_PREFIX}{model}")
}

/// Whether an actor is a model rather than a person or a schedule.
#[must_use]
pub fn is_ai_actor(actor: &str) -> bool {
    actor.starts_with(ACTOR_PREFIX)
}

/// How many pairs are asked about at once. Small on purpose: the job holds the
/// dataset's single writer slot while it runs, so it should finish, and four
/// concurrent low-effort calls finish a 200-pair run in minutes without
/// tripping a rate limit that would stop it early.
pub const CONCURRENCY: usize = 4;

/// The adjudicate pod's deadline. A capped run is minutes; an hour leaves room
/// for the API's own retries without letting a wedged run hold the dataset.
pub const POD_TIMEOUT_SECS: u64 = 3600;

/// The deployment's model key, as er-api holds it and hands it to an
/// `ai_review` pod per attempt.
///
/// Read from `ER_ANTHROPIC_API_KEY` (and `ER_ANTHROPIC_BASE_URL`, for a
/// deployment that routes elsewhere). The chart fills it from the same secret
/// key the web app reads, so the two never disagree about whether AI is
/// available.
#[derive(Clone, PartialEq, Eq)]
pub struct Deployment {
    pub api_key: String,
    pub base_url: String,
}

impl std::fmt::Debug for Deployment {
    // Hand-written so a `{:?}` can never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deployment")
            .field("api_key", &"<redacted>")
            .field("base_url", &self.base_url)
            .finish()
    }
}

impl Deployment {
    /// The deployment's key from the environment; `None` when it holds none.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let api_key = std::env::var("ER_ANTHROPIC_API_KEY")
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())?;
        let base_url = std::env::var("ER_ANTHROPIC_BASE_URL")
            .ok()
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| er_ai::anthropic::DEFAULT_BASE_URL.to_string());
        Some(Self { api_key, base_url })
    }

    /// The work order's `connection` for an `ai_review` attempt.
    #[must_use]
    pub fn connection(&self) -> Value {
        json!({ "api_key": self.api_key, "base_url": self.base_url })
    }

    /// The key back out of a work order's `connection`.
    #[must_use]
    pub fn from_connection(connection: &Value) -> Option<Self> {
        let api_key = connection.get("api_key")?.as_str()?.to_string();
        let base_url = connection.get("base_url")?.as_str()?.to_string();
        (!api_key.is_empty()).then_some(Self { api_key, base_url })
    }
}

/// What `prepare` decided, handed to the pod.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiReviewPlan {
    /// The run whose finish queued the job; `None` when started by hand.
    pub run_id: Option<String>,
    pub mode: AiReviewMode,
    pub min_confidence: f64,
    /// The policy's `max_decisions_per_run`: the most pairs this job sends.
    pub max_pairs: i64,
    /// The model asked: the org's choice, else the deployment default.
    pub model: String,
    /// Whether the dataset resolves accounts rather than people, which decides
    /// the standardized relation the records are read from.
    pub account: bool,
    /// The cursor: the queue position (`created_at`, as lake text) of the
    /// newest pair already judged in this dataset, or `None` for the first job.
    pub after_created_at: Option<String>,
    /// The cursor's tie-break: that pair's review id (empty with no cursor).
    pub after_id: String,
}

impl er_dag::PlanDoc for AiReviewPlan {
    const STABLE_NAME: &'static str = "ai_review_plan";
}

/// One pair the model was asked about, and its answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Judged {
    pub review_id: String,
    pub rec_a_key: String,
    pub rec_b_key: String,
    pub match_probability: Option<f64>,
    /// The review's queue position, as lake text (`YYYY-MM-DD HH:MM:SS.ffffff`).
    pub review_created_at: String,
    /// `match`, `no_match` or `skip`; `None` when the model abstained.
    pub verdict: Option<String>,
    pub confidence: Option<f64>,
    pub reasoning: Option<String>,
    /// `refused`, `truncated` or `unusable`, when there is no verdict — or
    /// `no_record`, when a record of the pair has left the corpus and nothing
    /// was asked.
    pub abstention: Option<String>,
    /// The model that answered (the fallback, after a server-side fallback).
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// What the pod hands `settle`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiAdjudicated {
    /// Every pair judged, in queue order. A prefix of the candidates: a job
    /// that stopped early judged the pairs before the failure and none after,
    /// so the cursor never skips a pair that was not judged.
    pub judged: Vec<Judged>,
    /// Open grey-band pairs still after the last judged one — the pairs this
    /// job did not reach, for the next run or a person.
    pub left: i64,
    /// Why the job stopped before its cap, when it did.
    pub stopped: Option<String>,
    /// Calls that reached the API but whose pair is not in `judged` (in flight
    /// when a failure stopped the job). Still metered: they still cost.
    pub unrecorded_calls: i64,
    pub unrecorded_input_tokens: u64,
    pub unrecorded_output_tokens: u64,
}

impl er_dag::PlanDoc for AiAdjudicated {
    const STABLE_NAME: &'static str = "ai_adjudicated";
}

/// `settle`'s receipt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiReviewSettled {
    /// Pairs resolved under the model's name.
    pub decided: i64,
    /// Pairs the model answered that stay for a person.
    pub left_for_people: i64,
    pub abstained: i64,
    /// Pairs the job did not reach.
    pub not_reached: i64,
    /// True when the org's switch was off by the time the answers arrived, so
    /// nothing was acted on.
    pub halted: bool,
    /// The correction pass that applies the decisions, when any were staged.
    pub apply_job: Option<String>,
}

impl er_dag::PlanDoc for AiReviewSettled {
    const STABLE_NAME: &'static str = "ai_review_settled";
}

/// What the policy does with one answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    /// Resolve the pair: `match` or `no_match`.
    Decide(&'static str),
    /// Record the answer; the pair stays in the queue for a person.
    Leave,
    /// No verdict to act on.
    Abstained,
}

impl Disposition {
    /// The `ai_adjudications.outcome` this records as.
    #[must_use]
    pub fn outcome(self) -> &'static str {
        match self {
            Disposition::Decide(_) => "decided",
            Disposition::Leave => "left",
            Disposition::Abstained => "abstained",
        }
    }
}

/// Apply the policy to one answer.
///
/// - An abstention is never a verdict (#1611): it leaves the pair.
/// - `skip` is an honest answer, not a decision: it leaves the pair.
/// - Only `decide`, with AI still on, at or above `min_confidence`, resolves.
#[must_use]
pub fn disposition(
    mode: AiReviewMode,
    min_confidence: f64,
    ai_enabled: bool,
    judged: &Judged,
) -> Disposition {
    let Some(verdict) = judged.verdict.as_deref() else {
        return Disposition::Abstained;
    };
    if !ai_enabled || mode != AiReviewMode::Decide {
        return Disposition::Leave;
    }
    let confident = judged.confidence.is_some_and(|c| c >= min_confidence);
    match verdict {
        "match" if confident => Disposition::Decide("match"),
        "no_match" if confident => Disposition::Decide("no_match"),
        _ => Disposition::Leave,
    }
}

/// Each record a candidate names, by key: its mapped attributes, as the
/// review surface reads them.
pub type Records = std::collections::BTreeMap<String, Map<String, Value>>;

/// One pair to judge, as the lake raised it.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub review_id: String,
    pub rec_a_key: String,
    pub rec_b_key: String,
    pub match_probability: Option<f64>,
    pub review_created_at: String,
}

/// The lake's timestamp text for a cursor: what `CAST(… AS TIMESTAMP)` reads
/// back to the same microsecond.
#[must_use]
pub fn lake_timestamp(at: &chrono::DateTime<chrono::Utc>) -> String {
    at.format("%Y-%m-%d %H:%M:%S%.6f").to_string()
}

/// Read the pairs to judge and the records they name.
///
/// # Errors
/// A lake read failing.
pub fn read_candidates(
    session: &dedupe_core::Session,
    plan: &AiReviewPlan,
) -> Result<(Vec<Candidate>, Records, i64), String> {
    let snapshot = session
        .latest_snapshot_version()
        .map_err(|e| e.to_string())?;
    let rows = match er_entities::review::read::ai_candidates(
        session.connection(),
        snapshot,
        plan.after_created_at.as_deref(),
        &plan.after_id,
        plan.max_pairs.max(1),
    ) {
        Ok(rows) => rows,
        // A dataset that has never run has no queue, which is no pairs.
        Err(e) if crate::read::is_missing_table(&e.to_string(), "review_queue") => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    let candidates: Vec<Candidate> = rows
        .into_iter()
        .filter_map(|r| {
            Some(Candidate {
                review_id: r.id,
                rec_a_key: r.rec_a_key?,
                rec_b_key: r.rec_b_key?,
                match_probability: r.match_probability,
                review_created_at: lake_timestamp(&r.created_at),
            })
        })
        .collect();
    // What is left once these are judged: the same predicate after the last.
    let (after_created_at, after_id) = candidates.last().map_or_else(
        || (plan.after_created_at.clone(), plan.after_id.clone()),
        |c| (Some(c.review_created_at.clone()), c.review_id.clone()),
    );
    let left = er_entities::review::read::ai_candidates_left(
        session.connection(),
        snapshot,
        after_created_at.as_deref(),
        &after_id,
    )
    .ok()
    .and_then(|rows| rows.into_iter().next())
    .and_then(|r| r.n)
    .unwrap_or(0);

    let mut keys: Vec<String> = Vec::with_capacity(candidates.len() * 2);
    for c in &candidates {
        for key in [&c.rec_a_key, &c.rec_b_key] {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }
    let mut records = Records::new();
    for item in crate::read::records_by_key(session, snapshot, &keys, plan.account)? {
        let key = item
            .get("record_key")
            .and_then(Value::as_str)
            .map(str::to_string);
        let attributes = item.get("attributes").and_then(Value::as_object).cloned();
        if let (Some(key), Some(attributes)) = (key, attributes) {
            records.insert(key, attributes);
        }
    }
    Ok((candidates, records, left))
}

/// Why a job's calls stopped.
#[derive(Debug, thiserror::Error)]
pub enum JudgeError {
    /// The key was refused: nothing will work until an operator replaces it.
    #[error("the model API refused the deployment key ({status})")]
    KeyRefused { status: u16 },
    /// Any other failure that produced no answer at all.
    #[error("calling the model")]
    Call(#[source] er_ai::anthropic::CallError),
}

fn classify(error: er_ai::anthropic::CallError) -> JudgeError {
    match error {
        er_ai::anthropic::CallError::Status { status, .. } if matches!(status, 401 | 403) => {
            JudgeError::KeyRefused { status }
        }
        other => JudgeError::Call(other),
    }
}

/// Ask the model about each candidate, `CONCURRENCY` at a time, in queue order.
///
/// Stops at the first failure, keeping the answers BEFORE it — the judged set
/// is always a prefix of the candidates, which is what lets the cursor advance
/// without skipping a pair. Answers that arrived after the failure in the same
/// batch are not recorded but are metered. `stop` is polled between batches,
/// so a canceled job stops asking.
///
/// # Errors
/// Only when the very first batch fails outright: a job that judged nothing
/// and could not reach the model is a failed job, and says why.
pub async fn judge(
    client: &er_ai::anthropic::Client,
    candidates: &[Candidate],
    records: &Records,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<AiAdjudicated, JudgeError> {
    let mut out = AiAdjudicated::default();
    for batch in candidates.chunks(CONCURRENCY) {
        if stop() {
            out.stopped = Some("the job was canceled".to_string());
            break;
        }
        let calls = batch.iter().map(|c| async move {
            match (records.get(&c.rec_a_key), records.get(&c.rec_b_key)) {
                (Some(a), Some(b)) => {
                    Some(er_ai::adjudicate::adjudicate(client, a, b, c.match_probability).await)
                }
                // A review outliving one of its records is a real state, and
                // not the model's to guess at: no call, and the pair is
                // judged as an abstention so the cursor can pass it.
                _ => None,
            }
        });
        let results = futures_util::future::join_all(calls).await;
        let mut failure: Option<JudgeError> = None;
        for (candidate, result) in batch.iter().zip(results) {
            if failure.is_some() {
                // Past the failure: metered, never recorded.
                if let Some(Ok(outcome)) = result {
                    let usage = usage_of(&outcome);
                    out.unrecorded_calls += 1;
                    out.unrecorded_input_tokens += usage.input_tokens;
                    out.unrecorded_output_tokens += usage.output_tokens;
                }
                continue;
            }
            match result {
                Some(Ok(outcome)) => out.judged.push(judged(candidate, client.model(), &outcome)),
                None => out.judged.push(Judged {
                    abstention: Some("no_record".to_string()),
                    ..judged_shell(candidate, client.model())
                }),
                Some(Err(e)) => failure = Some(classify(e)),
            }
        }
        if let Some(failure) = failure {
            if out.judged.is_empty() {
                return Err(failure);
            }
            out.stopped = Some(crate::errfmt::chain(&failure));
            break;
        }
    }
    Ok(out)
}

fn usage_of(outcome: &er_ai::adjudicate::Outcome) -> er_ai::anthropic::Usage {
    match outcome {
        er_ai::adjudicate::Outcome::Recommended { usage, .. }
        | er_ai::adjudicate::Outcome::Abstained { usage, .. } => *usage,
    }
}

fn judged_shell(c: &Candidate, model: &str) -> Judged {
    Judged {
        review_id: c.review_id.clone(),
        rec_a_key: c.rec_a_key.clone(),
        rec_b_key: c.rec_b_key.clone(),
        match_probability: c.match_probability,
        review_created_at: c.review_created_at.clone(),
        verdict: None,
        confidence: None,
        reasoning: None,
        abstention: None,
        model: model.to_string(),
        input_tokens: 0,
        output_tokens: 0,
    }
}

fn judged(c: &Candidate, asked: &str, outcome: &er_ai::adjudicate::Outcome) -> Judged {
    let usage = usage_of(outcome);
    let base = Judged {
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        ..judged_shell(c, asked)
    };
    match outcome {
        er_ai::adjudicate::Outcome::Recommended {
            recommendation,
            model,
            ..
        } => Judged {
            verdict: Some(recommendation.verdict.as_str().to_string()),
            confidence: Some(recommendation.confidence),
            reasoning: Some(recommendation.reasoning.clone()),
            model: if model.is_empty() {
                asked.to_string()
            } else {
                model.clone()
            },
            ..base
        },
        er_ai::adjudicate::Outcome::Abstained { why, .. } => Judged {
            abstention: Some(
                match why {
                    er_ai::adjudicate::Abstention::Refused { .. } => "refused",
                    er_ai::adjudicate::Abstention::Truncated => "truncated",
                    er_ai::adjudicate::Abstention::Unusable => "unusable",
                }
                .to_string(),
            ),
            ..base
        },
    }
}

/// The model client for a plan: the deployment key, the plan's model, low
/// effort — a one-pair judgement, not a long task (`ai-execution.md`).
///
/// # Errors
/// The HTTP client could not be built.
pub fn client(
    deployment: &Deployment,
    model: &str,
) -> Result<er_ai::anthropic::Client, er_ai::anthropic::CallError> {
    client_with(deployment, model, er_ai::anthropic::Effort::Low)
}

/// The model client at a chosen effort: a config draft or a starter asks for
/// more than a one-pair judgement (#1717).
///
/// # Errors
/// The HTTP client could not be built.
pub fn client_with(
    deployment: &Deployment,
    model: &str,
    effort: er_ai::anthropic::Effort,
) -> Result<er_ai::anthropic::Client, er_ai::anthropic::CallError> {
    let mut config = er_ai::anthropic::Config::new(deployment.api_key.clone());
    config.base_url.clone_from(&deployment.base_url);
    config.model = model.to_string();
    config.effort = Some(effort);
    er_ai::anthropic::Client::new(config)
}

/// The published config of a dataset, from its env's `ER_CONFIG_PATH`.
/// Reading a YAML file is not opening a lake, so a control task may.
///
/// # Errors
/// The env names no config, or it cannot be read or parsed.
pub fn published_config(lake_env: &Value) -> Result<er_config::Config, String> {
    let path = lake_env
        .get("ER_CONFIG_PATH")
        .and_then(Value::as_str)
        .ok_or("the dataset's env names no ER_CONFIG_PATH")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("reading {path}: {e}"))?;
    er_config::load_config_str(&text).map_err(|e| crate::errfmt::chain(&e))
}

/// Cancel every AI review the org has queued or running (#1613): switching AI
/// off stops it now, not at the next settle. Returns how many were canceled.
///
/// # Errors
/// A Postgres read or cancel failing.
pub async fn cancel_for_org(
    client: &tokio_postgres::Client,
    org_id: &str,
) -> Result<usize, tokio_postgres::Error> {
    let mut canceled = 0;
    for job in crate::pg::list_jobs(client, org_id).await? {
        if job.kind != KIND || !matches!(job.state.as_str(), "queued" | "dispatching" | "running") {
            continue;
        }
        let rows = er_entities::job::update::cancel(client, &job.id, org_id).await?;
        if let Some(updated) = rows.into_iter().next() {
            if updated.state == "canceled" {
                let _ = crate::webhook::emit_job_event(client, &updated, None).await;
            }
            canceled += 1;
        }
    }
    Ok(canceled)
}

/// The run kinds whose finish computes a review band.
const RUN_KINDS: [&str; 2] = ["run_all_full", "run_all_incremental"];

/// After a run settles, queue the dataset's AI review when its policy and the
/// org's switch both allow one (#1613).
///
/// Idempotent per run: the idempotency key is the run's id, so a settle seen
/// twice queues one job. Best-effort and silent on the ordinary "no" — most
/// datasets have no policy — and logged on a real failure, because the run
/// itself succeeded and must stay succeeded.
pub async fn enqueue_after_run(client: &tokio_postgres::Client, settled: &er_entities::job::Job) {
    if settled.state != "succeeded" || !RUN_KINDS.contains(&settled.kind.as_str()) {
        return;
    }
    let Some(dataset_id) = settled.dataset_id.as_deref() else {
        return;
    };
    match should_review(client, &settled.org_id, dataset_id).await {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => {
            tracing::warn!(er.job_id = %settled.id, error = %e, "the AI review after this run was not considered");
            return;
        }
    }
    let idem = format!("ai-review:{}", settled.id);
    let params = json!({ "run_id": settled.id, "trigger": "run" });
    if let Err(e) = crate::pg::enqueue(
        client,
        &settled.org_id,
        Some(dataset_id),
        KIND,
        0,
        Some(&idem),
        Some(&params),
        crate::pg::Provenance::actor("schedule:ai_review"),
    )
    .await
    {
        tracing::warn!(er.job_id = %settled.id, error = %e, "the AI review after this run was not queued");
    }
}

async fn should_review(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
) -> Result<bool, String> {
    let settings = crate::pg::ai_settings(client, org_id)
        .await
        .map_err(|e| crate::errfmt::chain(&e))?;
    // Off for the org beats every policy; an org on its own key is not run
    // unattended (the deployment's key would be billed for it).
    if !settings.enabled || settings.own_key {
        return Ok(false);
    }
    let Some(org) = crate::pg::get_org_by_id(client, org_id)
        .await
        .map_err(|e| crate::errfmt::chain(&e))?
    else {
        return Ok(false);
    };
    let Some((env, _)) = crate::pg::lake_env_for_job(client, &org, Some(dataset_id))
        .await
        .map_err(|e| crate::errfmt::chain(&e))?
    else {
        return Ok(false);
    };
    Ok(published_config(&env)?.review.ai.is_active())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(verdict: Option<&str>, confidence: Option<f64>) -> Judged {
        Judged {
            review_id: "r".into(),
            rec_a_key: "crm:1".into(),
            rec_b_key: "crm:2".into(),
            match_probability: Some(0.7),
            review_created_at: "2026-01-03 00:00:00.000000".into(),
            verdict: verdict.map(str::to_string),
            confidence,
            reasoning: verdict.map(|_| "the emails agree".to_string()),
            abstention: verdict.is_none().then(|| "refused".to_string()),
            model: "claude-opus-5-5".into(),
            input_tokens: 10,
            output_tokens: 5,
        }
    }

    #[test]
    fn decide_resolves_only_confident_verdicts() {
        let d = |v, c| disposition(AiReviewMode::Decide, 0.9, true, &answer(v, c));
        assert_eq!(d(Some("match"), Some(0.95)), Disposition::Decide("match"));
        assert_eq!(
            d(Some("no_match"), Some(0.9)),
            Disposition::Decide("no_match")
        );
        assert_eq!(d(Some("match"), Some(0.89)), Disposition::Leave);
        assert_eq!(d(Some("skip"), Some(0.99)), Disposition::Leave);
        assert_eq!(d(None, None), Disposition::Abstained);
    }

    #[test]
    fn recommend_and_a_switched_off_org_never_resolve() {
        let confident = answer(Some("match"), Some(1.0));
        assert_eq!(
            disposition(AiReviewMode::Recommend, 0.5, true, &confident),
            Disposition::Leave
        );
        assert_eq!(
            disposition(AiReviewMode::Decide, 0.5, false, &confident),
            Disposition::Leave,
            "AI switched off after the calls: nothing is acted on"
        );
        // An abstention stays an abstention whatever the policy says.
        assert_eq!(
            disposition(AiReviewMode::Decide, 0.0, true, &answer(None, None)),
            Disposition::Abstained
        );
    }

    #[test]
    fn the_actor_names_the_model_and_is_recognised_as_one() {
        assert_eq!(actor("claude-opus-5-5"), "ai:claude-opus-5-5");
        assert!(is_ai_actor(&actor("claude-opus-5-5")));
        assert!(!is_ai_actor("user:admin@acme.dev"));
        assert!(!is_ai_actor("schedule:approval:approved"));
    }

    #[test]
    fn the_key_round_trips_through_the_work_order_and_never_prints() {
        let deployment = Deployment {
            api_key: "sk-ant-deployment".into(),
            base_url: "http://127.0.0.1:9".into(),
        };
        assert_eq!(
            Deployment::from_connection(&deployment.connection()),
            Some(deployment.clone())
        );
        assert_eq!(Deployment::from_connection(&Value::Null), None);
        assert_eq!(
            Deployment::from_connection(&json!({ "api_key": "", "base_url": "x" })),
            None
        );
        assert!(!format!("{deployment:?}").contains("sk-ant"));
    }

    #[test]
    fn a_cursor_timestamp_is_lake_text_to_the_microsecond() {
        let at = chrono::DateTime::parse_from_rfc3339("2026-01-03T04:05:06.123456Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(lake_timestamp(&at), "2026-01-03 04:05:06.123456");
    }
}
