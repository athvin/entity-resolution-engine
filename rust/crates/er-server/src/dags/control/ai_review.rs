//! `ai_review`'s two control halves (#1613): `prepare` before the pod and
//! `settle` after it. Both are Postgres work — the org's switch, the cursor,
//! the staged actions, the judgements, the meter, the audit log — and neither
//! opens a lake (`tests/control_tasks_no_engine.rs`). The pod between them is
//! `tasks::AdjudicatePairs`; the module-level account is `crate::ai_review`.

use er_dag::{ControlCtx, ControlTask, Outcome, Plan, TaskError};
use serde_json::json;

use super::super::PgClient;
use crate::ai_review::{
    AiAdjudicated, AiReviewPlan, AiReviewSettled, Disposition, actor, disposition, lake_timestamp,
    published_config,
};

fn transient(context: &str, e: &tokio_postgres::Error) -> TaskError {
    TaskError::Failed(
        er_errors::ErError::stage_failure(format!("{context}: {}", crate::errfmt::chain(e)))
            .with_class(er_errors::ErrorClass::TransientIo),
    )
}

fn precondition(message: String) -> TaskError {
    TaskError::Failed(er_errors::ErError::precondition(message))
}

/// Decide whether the job runs at all, and hand the pod what it needs.
///
/// The order of the checks is the precedence of the rules:
///
/// 1. **The org's switch beats everything.** Off is a skip — zero calls, zero
///    decisions — whatever the dataset's policy says.
/// 2. **An org on its own key is not run unattended.** That key is sealed in
///    the web app, which er-server cannot open yet, and running on the
///    deployment's key instead would bill the deployment for a tenant that
///    chose to pay for itself. Refused with that reason, because the job only
///    exists if someone asked for it.
/// 3. **No deployment provider is an operator's problem**, and fails naming
///    what to set — the key on the first-party API, the region on Bedrock — a
///    skip would make a misconfigured deployment look like a dataset with
///    nothing to review.
/// 4. **The dataset's policy off** is a skip: the policy changed after the run
///    queued the job.
#[derive(Default)]
pub struct PrepareAiReview {
    /// What this dispatcher's environment says about the deployment's
    /// provider (#1812). The pod receives the provider itself from er-api,
    /// which reads the same variables: the key on the first-party API, only
    /// the region and the profile on Bedrock.
    pub deployment: crate::ai_review::Availability,
}

impl ControlTask<PgClient> for PrepareAiReview {
    const NAME: &'static str = "prepare";
    const VERSION: u32 = 1;
    type Input = ();
    type Output = Plan<AiReviewPlan>;

    async fn run(
        &mut self,
        ctx: &mut ControlCtx<'_, PgClient>,
        (): Self::Input,
    ) -> Result<Outcome<Self::Output>, TaskError> {
        let order = ctx.order;
        let Some(dataset_id) = order.dataset_id.as_deref() else {
            return Err(precondition(
                "an ai_review job must name a dataset".to_string(),
            ));
        };
        let settings = crate::pg::ai_settings(ctx.client, &order.org_id)
            .await
            .map_err(|e| transient("reading the org's AI settings", &e))?;
        if !settings.enabled {
            tracing::info!(er.job_id = %order.job_id, "AI is switched off for this org; the AI review does nothing");
            return Err(TaskError::Skip);
        }
        if settings.own_key {
            return Err(precondition(
                "this org uses its own model key, and unattended AI review runs only on the \
                 deployment's key until er-server can hold a bring-your-own key; the pairs stay \
                 in the review queue"
                    .to_string(),
            ));
        }
        let deployment_model = match &self.deployment {
            crate::ai_review::Availability::Ready { model } => model.clone(),
            crate::ai_review::Availability::Unavailable(why) => {
                return Err(precondition(why.clone()));
            }
        };
        let config = published_config(&order.lake_env).map_err(|m| {
            TaskError::Failed(er_errors::ErError::config(format!(
                "reading the dataset's published config: {m}"
            )))
        })?;
        let policy = config.review.ai;
        if !policy.is_active() {
            tracing::info!(er.job_id = %order.job_id, "the dataset's review.ai policy is off; the AI review does nothing");
            return Err(TaskError::Skip);
        }
        let cursor =
            er_entities::ai_adjudication::read::cursor(ctx.client, &order.org_id, dataset_id)
                .await
                .map_err(|e| transient("reading the AI review cursor", &e))?
                .into_iter()
                .next();
        let account = order
            .lake_env
            .get("ER_ENTITY_TYPE")
            .and_then(serde_json::Value::as_str)
            == Some("account");
        let plan = AiReviewPlan {
            run_id: order
                .params
                .get("run_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            mode: policy.mode,
            min_confidence: policy.min_confidence,
            max_pairs: i64::from(policy.max_decisions_per_run),
            // The deployment's model where the provider decides it (Bedrock's
            // inference profile); otherwise the org's choice, else the default.
            model: deployment_model
                .or(settings.model)
                .unwrap_or_else(|| er_ai::anthropic::DEFAULT_MODEL.to_string()),
            account,
            after_created_at: cursor
                .as_ref()
                .map(|c| lake_timestamp(&c.review_created_at)),
            after_id: cursor.map(|c| c.review_id).unwrap_or_default(),
        };
        let counters =
            json!({ "mode": plan.mode.as_str(), "model": plan.model, "cap": plan.max_pairs });
        Ok(Outcome::Done(Plan(plan), er_dag::Counters(counters)))
    }
}

/// Act on the answers: record every judgement, meter every call, stage each
/// decision exactly as a steward's resolution is staged, audit it, and queue
/// the correction pass that applies them.
///
/// **The switch is read again here**, because the calls take minutes and an
/// admin may have switched AI off while they ran: off now means every answer
/// is recorded and none is acted on.
///
/// Idempotent under a retry: a pair already recorded for this dataset is
/// skipped before anything is staged for it, the meter row is keyed by the
/// job, and the apply job's idempotency key is the job's id.
#[derive(Default)]
pub struct SettleAiReview;

impl ControlTask<PgClient> for SettleAiReview {
    const NAME: &'static str = "settle";
    const VERSION: u32 = 1;
    type Input = (Plan<AiReviewPlan>, Plan<AiAdjudicated>);
    type Output = Plan<AiReviewSettled>;

    async fn run(
        &mut self,
        ctx: &mut ControlCtx<'_, PgClient>,
        (plan, adjudicated): Self::Input,
    ) -> Result<Outcome<Self::Output>, TaskError> {
        let (plan, adjudicated) = (plan.0, adjudicated.0);
        let order = ctx.order;
        let client = ctx.client;
        let Some(dataset_id) = order.dataset_id.as_deref() else {
            return Err(precondition(
                "an ai_review job must name a dataset".to_string(),
            ));
        };
        let settings = crate::pg::ai_settings(client, &order.org_id)
            .await
            .map_err(|e| transient("reading the org's AI settings", &e))?;
        let org_name = crate::pg::get_org_by_id(client, &order.org_id)
            .await
            .map_err(|e| transient("reading the org", &e))?
            .map_or_else(|| order.org_id.clone(), |o| o.name);
        let dataset_name = crate::pg::get_dataset_by_id(client, dataset_id)
            .await
            .map_err(|e| transient("reading the dataset", &e))?
            .map_or_else(|| dataset_id.to_string(), |d| d.name);

        let mut receipt = AiReviewSettled {
            halted: !settings.enabled,
            not_reached: adjudicated.left,
            ..AiReviewSettled::default()
        };
        let (mut calls, mut abstentions, mut input_tokens, mut output_tokens) = (
            adjudicated.unrecorded_calls,
            0i64,
            adjudicated.unrecorded_input_tokens,
            adjudicated.unrecorded_output_tokens,
        );
        let mut decided_by: Option<String> = None;
        for judged in &adjudicated.judged {
            // A call is a call whatever came of it; a pair whose record had
            // left the corpus was never sent and cost nothing.
            if judged.abstention.as_deref() != Some("no_record") {
                calls += 1;
            }
            input_tokens += judged.input_tokens;
            output_tokens += judged.output_tokens;
            let seen = er_entities::ai_adjudication::read::by_review(
                client,
                &order.org_id,
                dataset_id,
                &judged.review_id,
            )
            .await
            .map_err(|e| transient("reading an earlier judgement", &e))?;
            if !seen.is_empty() {
                continue;
            }
            let fate = disposition(plan.mode, plan.min_confidence, settings.enabled, judged);
            let (resolution, action_id, staged_as) = match fate {
                Disposition::Decide(resolution) => {
                    let by = actor(&judged.model);
                    let action = json!({
                        "type": "resolve_review",
                        "review_id": judged.review_id,
                        "resolution": resolution,
                    });
                    let action_id = crate::pg::stage_action(
                        client,
                        &order.org_id,
                        Some(dataset_id),
                        &action,
                        &by,
                    )
                    .await
                    .map_err(|e| transient("staging the AI decision", &e))?;
                    (Some(resolution), Some(action_id), Some(by))
                }
                Disposition::Leave | Disposition::Abstained => (None, None, None),
            };
            match fate {
                Disposition::Decide(_) => receipt.decided += 1,
                Disposition::Leave => receipt.left_for_people += 1,
                Disposition::Abstained => {
                    receipt.abstained += 1;
                    if judged.abstention.as_deref() != Some("no_record") {
                        abstentions += 1;
                    }
                }
            }
            let review_created_at = chrono::NaiveDateTime::parse_from_str(
                &judged.review_created_at,
                "%Y-%m-%d %H:%M:%S%.f",
            )
            .map(|t| t.and_utc())
            .map_err(|e| {
                precondition(format!(
                    "the pod reported review {} raised at {:?}, which is not a lake timestamp: {e}",
                    judged.review_id, judged.review_created_at
                ))
            })?;
            er_entities::ai_adjudication::create::record(
                client,
                &er_ids::new_v7(),
                &order.org_id,
                dataset_id,
                &order.job_id,
                plan.run_id.as_deref(),
                &judged.review_id,
                &judged.rec_a_key,
                &judged.rec_b_key,
                judged.match_probability,
                review_created_at,
                fate.outcome(),
                judged.verdict.as_deref(),
                judged.confidence,
                judged.reasoning.as_deref(),
                judged.abstention.as_deref(),
                &judged.model,
                i64::try_from(judged.input_tokens).unwrap_or(i64::MAX),
                i64::try_from(judged.output_tokens).unwrap_or(i64::MAX),
                resolution,
                action_id.as_deref(),
                staged_as.as_deref(),
            )
            .await
            .map_err(|e| transient("recording the AI judgement", &e))?;
            if let (Some(resolution), Some(by)) = (resolution, staged_as) {
                // One audit row per decision, under the model's name, carrying
                // what a person needs to judge it: the model, its confidence
                // and its reasoning.
                let _ = crate::pg::audit(
                    client,
                    &by,
                    Some(&org_name),
                    Some(&dataset_name),
                    "ai.decide",
                    &json!({
                        "review_id": judged.review_id,
                        "resolution": resolution,
                        "rec_a_key": judged.rec_a_key,
                        "rec_b_key": judged.rec_b_key,
                        "model": judged.model,
                        "confidence": judged.confidence,
                        "reasoning": judged.reasoning,
                        "match_probability": judged.match_probability,
                        "action_id": action_id,
                        "job_id": order.job_id,
                    }),
                )
                .await;
                decided_by = Some(by);
            }
        }

        if calls > 0 {
            er_entities::ai_usage_record::create::record(
                client,
                &er_ids::new_v7(),
                &order.org_id,
                dataset_id,
                &order.job_id,
                crate::ai_review::PURPOSE,
                &plan.model,
                calls,
                abstentions,
                i64::try_from(input_tokens).unwrap_or(i64::MAX),
                i64::try_from(output_tokens).unwrap_or(i64::MAX),
            )
            .await
            .map_err(|e| transient("metering the AI calls", &e))?;
        }

        if let Some(by) = decided_by {
            let idem = format!("ai-review-apply:{}", order.job_id);
            let job = crate::pg::enqueue(
                client,
                &order.org_id,
                Some(dataset_id),
                "apply_corrections",
                0,
                Some(&idem),
                Some(&json!({ "skip_ingest": true })),
                crate::pg::Provenance::actor(&by),
            )
            .await
            .map_err(|e| transient("queueing the pass that applies the AI decisions", &e))?;
            receipt.apply_job = Some(job.id);
        }

        let summary = json!({
            "job_id": order.job_id,
            "run_id": plan.run_id,
            "model": plan.model,
            "mode": plan.mode.as_str(),
            "min_confidence": plan.min_confidence,
            "decided": receipt.decided,
            "left_for_people": receipt.left_for_people,
            "abstained": receipt.abstained,
            "not_reached": receipt.not_reached,
            "halted": receipt.halted,
            "stopped": adjudicated.stopped,
        });
        // One summary row per review that judged anything; a run with nothing
        // new in its grey band leaves no trace in the audit log.
        if !adjudicated.judged.is_empty() {
            let _ = crate::pg::audit(
                client,
                &actor(&plan.model),
                Some(&org_name),
                Some(&dataset_name),
                "ai.review",
                &summary,
            )
            .await;
        }
        Ok(Outcome::Done(Plan(receipt), er_dag::Counters(summary)))
    }
}
