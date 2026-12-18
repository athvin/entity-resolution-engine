//! `deliver`'s three control tasks (#1607, #1848): `prepare_delivery` before
//! the pod, `push_delivery` after it, and `settle_delivery` last. None opens a
//! lake (`tests/control_tasks_no_engine.rs`). Prepare and settle are Postgres
//! work — the binding, the connection, the run, the journal, the connection's
//! health and the webhook outbox. The push is the transfer into the
//! customer's account, which only the connector runs. The pod between prepare
//! and the push is `tasks::StageDelivery`; the module-level account is
//! `crate::result_delivery`.

use er_dag::{ControlCtx, ControlTask, Outcome, Plan, TaskError};
use serde_json::json;

use super::super::PgClient;
use crate::result_delivery::{
    DeliverParams, DeliveryPlan, DeliveryReport, DeliverySettled, Failure, FailureClass,
    ItemOutcome, ItemState, KeyVars, PlannedItem, S3Destination, S3Transport, StagedReport,
    StagedState, Staging, Stamp,
};

fn transient(context: &str, e: &tokio_postgres::Error) -> TaskError {
    TaskError::Failed(
        er_errors::ErError::stage_failure(format!("{context}: {}", crate::errfmt::chain(e)))
            .with_class(er_errors::ErrorClass::TransientIo),
    )
}

fn precondition(message: impl Into<String>) -> TaskError {
    TaskError::Failed(er_errors::ErError::precondition(message.into()))
}

/// Resolve what to deliver, and journal it before anything is written.
///
/// Everything is resolved inside the job's own scope: the binding by
/// (dataset, id), the connection by (org, id), the run among the dataset's own
/// succeeded runs. The params name a binding and perhaps a run; they never
/// name a bucket, a key or a role, so a job cannot be pointed anywhere its
/// destination does not already go.
///
/// Skips — the job does nothing and succeeds — when the binding was removed
/// after the job was queued, when no run has succeeded yet, and when every
/// kind of the run is already `sent` (the exactly-once guard).
pub struct PrepareDelivery {
    pub egress: crate::urlguard::Egress,
}

impl Default for PrepareDelivery {
    fn default() -> Self {
        Self {
            egress: crate::urlguard::Egress::Guarded,
        }
    }
}

impl ControlTask<PgClient> for PrepareDelivery {
    const NAME: &'static str = "prepare_delivery";
    const VERSION: u32 = 1;
    type Input = ();
    type Output = Plan<DeliveryPlan>;

    #[allow(clippy::too_many_lines)] // one resolution, read top to bottom
    async fn run(
        &mut self,
        ctx: &mut ControlCtx<'_, PgClient>,
        (): Self::Input,
    ) -> Result<Outcome<Self::Output>, TaskError> {
        let order = ctx.order;
        let Some(dataset_id) = order.dataset_id.as_deref() else {
            return Err(precondition("a deliver job must name a dataset"));
        };
        let params = DeliverParams::from_params(&order.params).map_err(precondition)?;
        let Some(binding) =
            er_entities::dataset_binding::read::by_id(ctx.client, dataset_id, &params.binding_id)
                .await
                .map_err(|e| transient("reading the destination", &e))?
                .into_iter()
                .next()
        else {
            tracing::info!(er.job_id = %order.job_id, er.binding_id = %params.binding_id, "the destination was removed; nothing to deliver");
            return Err(TaskError::Skip);
        };
        if binding.direction != "egress" {
            return Err(precondition(format!(
                "binding '{}' is a source, not a destination",
                binding.id
            )));
        }
        let Some(connection) =
            crate::pg::get_connection(ctx.client, &order.org_id, &binding.connection_id)
                .await
                .map_err(|e| transient("reading the destination's connection", &e))?
        else {
            return Err(precondition(format!(
                "the destination's connection '{}' has been retired; bind another",
                binding.connection_id
            )));
        };
        if connection.provider != "s3" {
            return Err(precondition(format!(
                "a {} connection is not a file destination",
                connection.provider
            )));
        }
        let settings = crate::connections::s3_settings_stored(&connection.settings)
            .map_err(|m| precondition(format!("the connection's settings: {m}")))?;
        if settings.host_identity {
            return Err(precondition(
                "a connection that uses this system's own identity reads the operator's ingest \
                 bucket and is never a destination; create an S3 connection with a role to \
                 deliver through",
            ));
        }
        // An id a caller chose, or one another connection holds, is never
        // used to assume a role (#1767): refused here, before a plan exists,
        // and recorded as the connection's health.
        match crate::pg::assume_refusal(ctx.client, &settings).await {
            Ok(Some(refusal)) => {
                let _ = er_entities::connection::update::record_check(
                    ctx.client,
                    false,
                    &refusal,
                    &order.org_id,
                    &connection.id,
                )
                .await;
                return Err(precondition(refusal));
            }
            Ok(None) => {}
            Err(e) => return Err(transient("checking the connection's external id", &e)),
        }
        if let Err(rejection) = crate::urlguard::check(&settings.endpoint(), self.egress).await {
            let detail = format!("refused the destination endpoint: {rejection}");
            let _ = er_entities::connection::update::record_check(
                ctx.client,
                false,
                &detail,
                &order.org_id,
                &connection.id,
            )
            .await;
            return Err(precondition(detail));
        }
        let run = er_entities::job::read::latest_succeeded_run(
            ctx.client,
            dataset_id,
            params.run_id.as_deref(),
        )
        .await
        .map_err(|e| transient("reading the run", &e))?
        .into_iter()
        .next();
        let Some(run) = run else {
            if let Some(run_id) = &params.run_id {
                return Err(precondition(format!(
                    "'{run_id}' is not a succeeded run of this dataset"
                )));
            }
            tracing::info!(er.job_id = %order.job_id, "no run has succeeded on this dataset yet; nothing to deliver");
            return Err(TaskError::Skip);
        };
        let Some(snapshot) = run.snapshot else {
            return Err(precondition(format!(
                "run '{}' published no snapshot to deliver from",
                run.id
            )));
        };
        let dataset = crate::pg::get_dataset_by_id(ctx.client, dataset_id)
            .await
            .map_err(|e| transient("reading the dataset", &e))?
            .ok_or_else(|| precondition("the dataset no longer exists"))?;
        let kinds: Vec<String> = binding
            .result_kinds
            .as_ref()
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|k| k.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let format = binding.format.clone().unwrap_or_default();
        let template = binding
            .path_template
            .clone()
            .unwrap_or_else(|| crate::bindings::DEFAULT_PATH_TEMPLATE.to_string());
        if kinds.is_empty() || format.is_empty() {
            return Err(precondition(
                "the destination names no result kinds or format",
            ));
        }
        // The run's date, not today's: a retry on another day must render the
        // same key, or it would deliver the run a second time beside the first.
        let date = run
            .finished_at
            .unwrap_or_else(chrono::Utc::now)
            .format("%Y-%m-%d")
            .to_string();
        // Where each kind is staged: the export location under the tenant's
        // own area, decided here so the connector never takes a location from
        // the pod (#1848). An enrolled org's S3 lake needs its prefix.
        let tenant_prefix = crate::exports::readers()
            .get(&order.org_id)
            .map(|reader| reader.prefix.clone());
        let mut items = Vec::new();
        for kind in &kinds {
            let rendered = crate::result_delivery::render_template(
                &template,
                &KeyVars {
                    dataset: &dataset.name,
                    kind,
                    run_id: &run.id,
                    snapshot,
                    date: &date,
                    format: &format,
                },
            )
            .map_err(precondition)?;
            let key = crate::result_delivery::object_key(&settings.prefix, &rendered);
            let row = er_entities::result_delivery::create::queue(
                ctx.client,
                &er_ids::new_v7(),
                &order.org_id,
                dataset_id,
                &binding.id,
                &connection.id,
                &run.id,
                kind,
                &format,
                snapshot,
                dataset.active_config_version,
                params.trigger.as_str(),
                &order.job_id,
                &key,
            )
            .await
            .map_err(|e| transient("queueing the delivery", &e))?
            .into_iter()
            .next()
            .ok_or_else(|| precondition("the delivery journal returned no row"))?;
            if row.state == "sent" {
                continue;
            }
            let staging =
                Staging::for_delivery(&order.lake_env, &row.id, &format, tenant_prefix.as_deref())
                    .map_err(|m| precondition(format!("where to stage {kind}: {m}")))?;
            items.push(PlannedItem {
                delivery_id: row.id,
                kind: kind.clone(),
                key: row.object_key.unwrap_or(key),
                staging,
            });
        }
        if items.is_empty() {
            tracing::info!(er.job_id = %order.job_id, er.binding_id = %binding.id, er.run_id = %run.id, "every result kind of this run is already delivered");
            return Err(TaskError::Skip);
        }
        let counters = json!({ "kinds": items.len(), "run_id": run.id, "snapshot": snapshot });
        Ok(Outcome::Done(
            Plan(DeliveryPlan {
                binding_id: binding.id,
                connection_id: connection.id,
                dataset: dataset.name,
                run_id: run.id,
                snapshot,
                config_version: dataset.active_config_version,
                format,
                trigger: params.trigger,
                destination: S3Destination {
                    bucket: settings.bucket,
                    prefix: settings.prefix,
                    region: settings.region,
                    role_arn: settings.role_arn,
                    external_id: settings.external_id,
                },
                items,
            }),
            er_dag::Counters(counters),
        ))
    }
}

/// Send what the pod staged to the customer's bucket (#1848).
///
/// The one control task that reaches into a customer's account, and so the one
/// the connector claims rather than the job loop's control pass: it runs in
/// the dispatcher, under the connector's untagged identity, and a long
/// transfer holds up no other job. Every kind goes through
/// [`crate::result_delivery::deliver`]'s protocol unchanged — exactly once per
/// (binding, run, kind), never over another delivery's object — reading the
/// staged artifact as it streams. A kind the pod could not stage stays failed
/// with the pod's reason; a refusal by the destination stops the rest, as
/// every later kind would be refused the same way.
///
/// Where each artifact is read from comes from the PLAN. The pod's report
/// contributes only what it measured, which the transfer checks against what
/// it actually sent.
pub struct PushDelivery {
    pub egress: crate::urlguard::Egress,
}

impl Default for PushDelivery {
    fn default() -> Self {
        Self {
            egress: crate::urlguard::Egress::Guarded,
        }
    }
}

impl ControlTask<PgClient> for PushDelivery {
    const NAME: &'static str = crate::result_delivery::PUSH_TASK;
    const VERSION: u32 = 1;
    type Input = (Plan<DeliveryPlan>, Plan<StagedReport>);
    type Output = Plan<DeliveryReport>;

    async fn run(
        &mut self,
        ctx: &mut ControlCtx<'_, PgClient>,
        (plan, staged): Self::Input,
    ) -> Result<Outcome<Self::Output>, TaskError> {
        let (plan, staged) = (plan.0, staged.0);
        let settings = plan.destination.settings();
        // Checked again at the moment of use, here where the database is
        // (#1767): no other connection may hold this external id.
        match crate::pg::assume_refusal(ctx.client, &settings).await {
            Ok(Some(refusal)) => return Err(precondition(refusal)),
            Ok(None) => {}
            Err(e) => return Err(transient("checking the connection's external id", &e)),
        }
        if let Err(rejection) = crate::urlguard::check(&settings.endpoint(), self.egress).await {
            return Err(precondition(format!(
                "refused the destination endpoint: {rejection}"
            )));
        }
        let client = crate::connections::s3_client(&settings, "er-result-delivery")
            .await
            .map_err(precondition)?;
        let transport = S3Transport::new(client, &plan.destination.bucket, &settings.role_arn);
        let mut report = DeliveryReport::default();
        let mut refused: Option<Failure> = None;
        for item in &plan.items {
            let measured = staged
                .items
                .iter()
                .find(|s| s.delivery_id == item.delivery_id)
                .map(|s| &s.state);
            let state = match (measured, &refused) {
                (None, _) => ItemState::Failed {
                    failure: Failure::new(
                        FailureClass::Internal,
                        format!("the pod reported nothing for {}", item.kind),
                    ),
                },
                (Some(StagedState::Failed { failure }), _) => ItemState::Failed {
                    failure: failure.clone(),
                },
                (Some(StagedState::Staged { .. }), Some(refusal)) => ItemState::Failed {
                    failure: refusal.clone(),
                },
                (
                    Some(StagedState::Staged {
                        rows,
                        bytes,
                        sha256,
                    }),
                    None,
                ) => {
                    let stamp = Stamp {
                        delivery_id: item.delivery_id.clone(),
                        sha256: sha256.clone(),
                        rows: *rows,
                        bytes: *bytes,
                    };
                    match crate::result_delivery::deliver(&transport, &plan, item, &stamp, || {
                        crate::result_delivery::open_staged(&item.staging)
                    })
                    .await
                    {
                        Ok(state) => state,
                        Err(failure) => {
                            if failure.class == FailureClass::Access {
                                refused = Some(failure.clone());
                            }
                            ItemState::Failed { failure }
                        }
                    }
                }
            };
            report.items.push(ItemOutcome {
                delivery_id: item.delivery_id.clone(),
                kind: item.kind.clone(),
                key: item.key.clone(),
                state,
            });
        }
        // Spent either way: a retry is a new job, whose pod stages afresh.
        for item in &plan.items {
            crate::result_delivery::discard_staged(&item.staging).await;
        }
        let failed = report.failures().count();
        let counters = json!({
            "sent": report.items.len() - failed,
            "failed": failed,
        });
        Ok(Outcome::Done(Plan(report), er_dag::Counters(counters)))
    }
}

/// Journal what the pod did, tell the connection's health and the
/// subscribers, and fail the job — visibly, with the reason — when a kind was
/// not delivered.
///
/// Every write here is idempotent, so a retried settle records nothing twice:
/// `mark_sent` matches only an unsent row, `mark_failed` only a row this job
/// queued and nobody has settled yet.
#[derive(Default)]
pub struct SettleDelivery;

impl ControlTask<PgClient> for SettleDelivery {
    const NAME: &'static str = "settle_delivery";
    const VERSION: u32 = 1;
    type Input = (Plan<DeliveryPlan>, Plan<DeliveryReport>);
    type Output = Plan<DeliverySettled>;

    async fn run(
        &mut self,
        ctx: &mut ControlCtx<'_, PgClient>,
        (plan, report): Self::Input,
    ) -> Result<Outcome<Self::Output>, TaskError> {
        let (plan, report) = (plan.0, report.0);
        let order = ctx.order;
        let Some(dataset_id) = order.dataset_id.as_deref() else {
            return Err(precondition("a deliver job must name a dataset"));
        };
        let mut settled = DeliverySettled::default();
        for item in &report.items {
            // Only what this job planned: a report is the pod's word, and the
            // journal row ids it names must be the ones prepare handed it.
            if !plan
                .items
                .iter()
                .any(|p| p.delivery_id == item.delivery_id && p.key == item.key)
            {
                return Err(precondition(
                    "the delivery report names a row this job did not plan",
                ));
            }
            match &item.state {
                ItemState::Sent {
                    manifest_key,
                    rows,
                    bytes,
                    sha256,
                    ..
                } => {
                    er_entities::result_delivery::update::mark_sent(
                        ctx.client,
                        &item.key,
                        manifest_key,
                        *rows,
                        *bytes,
                        sha256,
                        dataset_id,
                        &item.delivery_id,
                    )
                    .await
                    .map_err(|e| transient("recording a delivery", &e))?;
                    settled.sent += 1;
                }
                ItemState::Failed { failure } => {
                    er_entities::result_delivery::update::mark_failed(
                        ctx.client,
                        failure.class.as_str(),
                        &failure.detail,
                        dataset_id,
                        &item.delivery_id,
                        &order.job_id,
                    )
                    .await
                    .map_err(|e| transient("recording a failed delivery", &e))?;
                    settled.failed += 1;
                }
            }
        }
        // The connection's health is its last use: a refusal is what a test of
        // it would have said, and a delivery that went through clears an older
        // failure rather than leaving it to read as current.
        let refusal = report
            .failures()
            .find(|(_, f)| f.class == FailureClass::Access)
            .map(|(_, f)| f.detail.clone());
        let health = match (&refusal, settled.sent) {
            (Some(detail), _) => Some((false, format!("result delivery: {detail}"))),
            (None, n) if n > 0 => Some((
                true,
                format!(
                    "delivered {n} result file(s) to {} as {}",
                    plan.destination.uri(&plan.destination.prefix),
                    plan.destination.role_arn
                ),
            )),
            (None, _) => None,
        };
        if let Some((ok, detail)) = health {
            let _ = er_entities::connection::update::record_check(
                ctx.client,
                ok,
                &detail,
                &order.org_id,
                &plan.connection_id,
            )
            .await;
        }
        let org_name = crate::pg::get_org_by_id(ctx.client, &order.org_id)
            .await
            .ok()
            .flatten()
            .map_or_else(|| order.org_id.clone(), |o| o.name);
        let event = if settled.failed == 0 {
            crate::result_delivery::EVENT_DELIVERED
        } else {
            crate::result_delivery::EVENT_FAILED
        };
        let data = crate::result_delivery::event_data(&org_name, &plan, &report, &order.job_id);
        if let Err(e) = crate::webhook::emit(
            ctx.client,
            &order.org_id,
            Some(dataset_id),
            &org_name,
            event,
            &data,
        )
        .await
        {
            tracing::warn!(er.job_id = %order.job_id, error = %e, "the delivery event was not recorded");
        }
        for (item, failure) in report.failures() {
            tracing::warn!(
                er.job_id = %order.job_id,
                er.binding_id = %plan.binding_id,
                er.delivery_id = %item.delivery_id,
                kind = %item.kind,
                error_class = failure.class.as_str(),
                "a result kind was not delivered"
            );
        }
        if settled.failed > 0 {
            let summary: Vec<String> = report
                .failures()
                .map(|(i, f)| format!("{} ({}): {}", i.kind, f.class.as_str(), f.detail))
                .collect();
            let message = format!(
                "{} of {} result kind(s) were not delivered: {}",
                settled.failed,
                report.items.len(),
                summary.join("; ")
            );
            // Never retryable here: the journal already holds the outcome, and
            // a settle re-run would only find it recorded. A retry is a new
            // delivery job, through the API or the next trigger. The job's class
            // says whether waiting can help: a refusal, a conflict or a
            // configuration problem needs someone to change something.
            let needs_a_change = report.failures().any(|(_, f)| {
                matches!(
                    f.class,
                    FailureClass::Access | FailureClass::Conflict | FailureClass::Precondition
                )
            });
            return Err(if needs_a_change {
                precondition(message)
            } else {
                TaskError::Failed(er_errors::ErError::stage_failure(message))
            });
        }
        let counters = json!({ "sent": settled.sent });
        Ok(Outcome::Done(Plan(settled), er_dag::Counters(counters)))
    }
}
