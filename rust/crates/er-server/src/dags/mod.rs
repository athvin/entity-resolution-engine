//! The compiled DAGs: one per job kind, in the leaf binary (dagr's own rule —
//! the registration lives where the dispatcher, the API and the pod all are).
//! `dag_for` is an exhaustive match, so a kind without a DAG does not compile;
//! [`verify_all`] runs every assembly at boot, so a graph problem is a refusal
//! to start, not a log line (batch-orchestration-design §3.2/§3.3).
//!
//! Every kind's every node has a runnable body, pod or control, and
//! `tests/dag_task_coverage.rs` is what holds that true — the dispatch tables
//! and the graphs are two lists that have to agree, and the one time they did
//! not, `profile`'s `reconcile_schema` had no arm and every profile job failed
//! at its first task.
//!
//! This note used to say Phase 1 shipped the graphs with "**no executor**" and
//! bodies that "refuse to run until `er-server exec-task` lands in Phase 2".
//! Phases 2 and 3 landed; the sentence did not move.

pub mod control;
pub mod edges;
pub mod plans;
pub mod tasks;

use er_dag::{Dag, DagBuilder, TriggerRule};

use control::{
    Activate, AdvanceSfCursor, ApplyMerges, ApplyUpserts, ConvertLeads, CreateCatalog,
    DrainActions, EmitWriteBack, PrepareAiReview, PrepareDelivery, PublishPreviews, PurgeDataset,
    PurgeOrg, PushDelivery, RegisterModel, RestoreMerges, SettleActions, SettleAiReview,
    SettleDelivery, StageApproved,
};
use tasks::{
    AdjudicatePairs, ApplyStaged, Assemble, CorrectReconcile, CorrectionsInit,
    CorrectionsReconcile, ExportResults, ExtractPull, Finish, GenerateGolden, Ingest, Init,
    LakeInit, Maintain, Match, MaterializePreviews, ProfileCorpus, Reconcile, ReconcileSchema,
    StageDelivery, Standardize, Train, WriteBackScan,
};

/// The lake session type every pod task body takes; fixed here so `er-dag`
/// never names the engine.
pub type Session = dedupe_core::Session;
/// The control-plane client every control task body takes.
pub type PgClient = tokio_postgres::Client;

type Builder = DagBuilder<Session, PgClient>;

/// The closed set of `jobs.kind` strings (§3.2). A `jobs.kind` that does not
/// parse is a terminal `config` failure at planning, named in `error_detail`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    RunAllFull,
    RunAllIncremental,
    Correct,
    Train,
    LakeMaintain,
    Profile,
    LakeMigrate,
    Provision,
    DatasetProvision,
    ApplyCorrections,
    ApplyApproved,
    Extract,
    Export,
    MergePreview,
    MergeApply,
    MergeRestore,
    UpsertApply,
    LeadConvert,
    DatasetPurge,
    OrgPurge,
    AiReview,
    Deliver,
}

impl JobKind {
    pub const ALL: [JobKind; 22] = [
        JobKind::RunAllFull,
        JobKind::RunAllIncremental,
        JobKind::Correct,
        JobKind::Train,
        JobKind::LakeMaintain,
        JobKind::Profile,
        JobKind::LakeMigrate,
        JobKind::Provision,
        JobKind::DatasetProvision,
        JobKind::ApplyCorrections,
        JobKind::ApplyApproved,
        JobKind::Extract,
        JobKind::Export,
        JobKind::MergePreview,
        JobKind::MergeApply,
        JobKind::MergeRestore,
        JobKind::UpsertApply,
        JobKind::LeadConvert,
        JobKind::DatasetPurge,
        JobKind::OrgPurge,
        JobKind::AiReview,
        JobKind::Deliver,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::RunAllFull => "run_all_full",
            JobKind::RunAllIncremental => "run_all_incremental",
            JobKind::Correct => "correct",
            JobKind::Train => "train",
            JobKind::LakeMaintain => "lake_maintain",
            JobKind::Profile => "profile",
            JobKind::LakeMigrate => "lake_migrate",
            JobKind::Provision => "provision",
            JobKind::DatasetProvision => "dataset_provision",
            JobKind::ApplyCorrections => "apply_corrections",
            JobKind::ApplyApproved => "apply_approved",
            JobKind::Extract => "extract",
            JobKind::Export => "export",
            JobKind::MergePreview => "merge_preview",
            JobKind::MergeApply => "merge_apply",
            JobKind::MergeRestore => "merge_restore",
            JobKind::UpsertApply => "upsert_apply",
            JobKind::LeadConvert => "lead_convert",
            JobKind::DatasetPurge => "dataset_purge",
            JobKind::OrgPurge => "org_purge",
            JobKind::AiReview => crate::ai_review::KIND,
            JobKind::Deliver => crate::result_delivery::KIND,
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        JobKind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The DAG a kind runs. `run_all_full` and `run_all_incremental` share one
    /// graph — the mode is a run parameter `init` resolves through the drift
    /// guard, not a shape (§3.5).
    #[must_use]
    pub fn dag_name(self) -> &'static str {
        match self {
            JobKind::RunAllFull | JobKind::RunAllIncremental => "run_all",
            other => other.as_str(),
        }
    }
}

/// The registry. Exhaustive: a kind without a DAG does not compile.
///
/// # Panics
/// A DAG that fails assembly is a programming error; [`verify_all`] surfaces
/// it at boot and `tests/dag_assembly.rs` at PR time.
#[must_use]
pub fn dag_for(kind: JobKind) -> Dag {
    match kind {
        JobKind::RunAllFull | JobKind::RunAllIncremental => run_all(),
        JobKind::Correct => correct(),
        JobKind::Train => train(),
        JobKind::LakeMaintain => lake_maintain(),
        JobKind::Profile => profile(),
        JobKind::LakeMigrate => lake_migrate(),
        JobKind::Provision => provision(),
        JobKind::DatasetProvision => dataset_provision(),
        JobKind::ApplyCorrections => apply_corrections(),
        JobKind::ApplyApproved => apply_approved(),
        JobKind::Extract => extract(),
        JobKind::Export => export(),
        JobKind::MergePreview => merge_preview(),
        JobKind::MergeApply => merge_apply(),
        JobKind::MergeRestore => merge_restore(),
        JobKind::DatasetPurge => dataset_purge(),
        JobKind::OrgPurge => org_purge(),
        JobKind::UpsertApply => upsert_apply(),
        JobKind::LeadConvert => lead_convert(),
        JobKind::AiReview => ai_review(),
        JobKind::Deliver => deliver(),
    }
}

/// Assemble every kind's DAG; called at boot so a refusal is a refusal to
/// start.
pub fn verify_all() {
    for kind in JobKind::ALL {
        let _ = dag_for(kind);
    }
}

/// What one executed pod task hands the attempt channel (§6.3 step 7).
pub struct PodTaskRun {
    pub skipped: bool,
    pub outcome: &'static str,
    pub output: serde_json::Value,
    pub counters: Option<serde_json::Value>,
}

/// Rehydrate the i-th positional input pin from the work order.
fn pin<T: er_dag::DurableOutput>(
    ctx: &er_dag::TaskCtx<'_, Session>,
    index: usize,
) -> Result<T, er_dag::TaskError> {
    let slot = ctx
        .order
        .input
        .get("pins")
        .and_then(|pins| pins.get(index))
        .ok_or_else(|| {
            er_dag::TaskError::Failed(er_errors::ErError::precondition(format!(
                "the work order carries no input pin {index} for {}",
                T::STABLE_NAME
            )))
        })?;
    T::rehydrate(slot).map_err(|e| {
        er_dag::TaskError::Failed(er_errors::ErError::precondition(format!(
            "input pin {index}: {}",
            crate::errfmt::chain(&e)
        )))
    })
}

fn completed<O: er_dag::DurableOutput>(
    outcome: er_dag::Outcome<O>,
) -> Result<PodTaskRun, er_dag::TaskError> {
    let (skipped, name, output, counters) = match outcome {
        er_dag::Outcome::Done(o, c) => (false, "done", o.serialize_reference(), Some(c.0)),
        er_dag::Outcome::NoOp(o) => (false, "no_op", o.serialize_reference(), None),
    };
    let output = output.map_err(|e| {
        er_dag::TaskError::Failed(er_errors::ErError::stage_failure(format!(
            "serializing the task's output reference: {}",
            crate::errfmt::chain(&e)
        )))
    })?;
    Ok(PodTaskRun {
        skipped,
        outcome: name,
        output,
        counters: counters.filter(|v| !v.is_null()),
    })
}

/// Run one CONTROL task body (§3.6): the Postgres half of a kind, executed
/// inside the dispatcher with the control plane's own credentials.
///
/// Mirrors [`run_pod_task`] and is deliberately separate: a control body is
/// structurally unable to open a lake (`tests/control_tasks_no_engine.rs`
/// enforces that by source scan), and a pod body is structurally unable to
/// reach Postgres. The dispatch table is what decides which half a task is.
///
/// # Errors
/// The body's own failure, or a precondition refusal for a task this build
/// does not run.
pub async fn run_control_task(
    kind: JobKind,
    task_id: &str,
    ctx: &mut er_dag::ControlCtx<'_, PgClient>,
    profile: &Result<Option<crate::provision::Profile>, crate::provision::ProfileError>,
    egress: crate::urlguard::Egress,
    ai_deployment: &crate::ai_review::Availability,
) -> Result<PodTaskRun, er_dag::TaskError> {
    use er_dag::ControlTask as _;
    match (kind, task_id) {
        // `ai_review` (#1613): the switch, the policy and the cursor before
        // the pod; the staging, the record and the meter after it.
        (JobKind::AiReview, "prepare") => completed(
            control::PrepareAiReview {
                deployment: ai_deployment.clone(),
            }
            .run(ctx, ())
            .await?,
        ),
        // `deliver` (#1607): the binding, the run and the journal before the
        // pod; the journal, the connection's health and the event after it.
        (JobKind::Deliver, "prepare_delivery") => {
            completed(control::PrepareDelivery { egress }.run(ctx, ()).await?)
        }
        // The one control task that reaches a customer's account. The
        // connector claims it (`claim_connector`), never the job loop's
        // control pass, so only the dispatcher's connector identity runs it.
        (JobKind::Deliver, crate::result_delivery::PUSH_TASK) => {
            let plan = control_pin::<er_dag::Plan<crate::result_delivery::DeliveryPlan>>(ctx, 0)?;
            let staged = control_pin::<er_dag::Plan<crate::result_delivery::StagedReport>>(ctx, 1)?;
            completed(
                control::PushDelivery { egress }
                    .run(ctx, (plan, staged))
                    .await?,
            )
        }
        (JobKind::Deliver, "settle_delivery") => {
            let plan = control_pin::<er_dag::Plan<crate::result_delivery::DeliveryPlan>>(ctx, 0)?;
            let report =
                control_pin::<er_dag::Plan<crate::result_delivery::DeliveryReport>>(ctx, 1)?;
            completed(control::SettleDelivery.run(ctx, (plan, report)).await?)
        }
        (JobKind::AiReview, "settle") => {
            let plan = control_pin::<er_dag::Plan<crate::ai_review::AiReviewPlan>>(ctx, 0)?;
            let judged = control_pin::<er_dag::Plan<crate::ai_review::AiAdjudicated>>(ctx, 1)?;
            completed(control::SettleAiReview.run(ctx, (plan, judged)).await?)
        }
        // `provision`: create_catalog and activate are control halves, with
        // lake_init the pod between them — the split §3.5 made because
        // anything opening a lake is a pod task.
        (JobKind::Provision | JobKind::DatasetProvision, "create_catalog") => completed(
            control::CreateCatalog::from_profile(profile)
                .run(ctx, ())
                .await?,
        ),
        (JobKind::Provision | JobKind::DatasetProvision, "activate") => {
            let lake = control_pin::<er_dag::Plan<plans::LakeInitialized>>(ctx, 0)?;
            completed(control::Activate.run(ctx, (lake,)).await?)
        }
        // `apply_approved` is the ONE kind with no pod task at all: it reads
        // tags and stages actions, both Postgres, and the merging is the
        // `apply_corrections` job it enqueues.
        (JobKind::ApplyApproved, "stage_approved") => {
            completed(control::StageApproved.run(ctx, ()).await?)
        }
        (JobKind::ApplyCorrections, "drain_actions") => {
            completed(control::DrainActions.run(ctx, ()).await?)
        }
        (JobKind::ApplyCorrections, "emit_write_back") => {
            let scanned = control_pin::<er_dag::Plan<plans::WriteBackScanned>>(ctx, 0)?;
            completed(control::EmitWriteBack.run(ctx, (scanned,)).await?)
        }
        (JobKind::ApplyCorrections, "settle_actions") => {
            let applied = control_pin::<er_dag::Plan<plans::StagedApplied>>(ctx, 0)?;
            let assembled = control_pin::<er_dag::LakeRef<edges::Assembled>>(ctx, 1)?;
            completed(
                control::SettleActions
                    .run(ctx, (applied, assembled))
                    .await?,
            )
        }
        (JobKind::Train, "register_model") => {
            let trained = control_pin::<er_dag::Plan<plans::TrainedModel>>(ctx, 0)?;
            completed(control::RegisterModel.run(ctx, (trained,)).await?)
        }
        // `extract`'s Postgres half: publish the staged delivery (enqueue the
        // ingest run) and advance the (dataset, source) watermark.
        // `merge_preview`'s Postgres half (#993): publish the built previews
        // and advance the checkpoint, in one transaction.
        // `merge_apply` (#995): the whole job is one control task — it calls
        // Salesforce and journals in Postgres; it never opens a lake.
        (JobKind::MergeApply, "apply_merges") => completed(
            control::ApplyMerges {
                egress,
                limits: crate::merge_apply::Limits::default(),
            }
            .run(ctx, ())
            .await?,
        ),
        // `merge_restore` (#996): one control task, like merge_apply.
        // `lead_convert` (#520): one control task.
        (JobKind::LeadConvert, "convert_leads") => {
            completed(control::ConvertLeads { egress }.run(ctx, ()).await?)
        }
        // `upsert_apply` (#998): one control task.
        (JobKind::UpsertApply, "apply_upserts") => {
            completed(control::ApplyUpserts { egress }.run(ctx, ()).await?)
        }
        // The purges (#544): one control task each; they open no lake.
        (JobKind::DatasetPurge, "purge_dataset") => completed(
            control::PurgeDataset::from_profile(profile)
                .run(ctx, ())
                .await?,
        ),
        (JobKind::OrgPurge, "purge_org") => completed(
            control::PurgeOrg::from_profile(profile)
                .run(ctx, ())
                .await?,
        ),
        (JobKind::MergeRestore, "restore_merges") => {
            completed(control::RestoreMerges { egress }.run(ctx, ()).await?)
        }
        (JobKind::MergePreview, "publish_previews") => {
            let built = control_pin::<er_dag::Plan<crate::preview_job::Materialized>>(ctx, 0)?;
            completed(control::PublishPreviews.run(ctx, (built,)).await?)
        }
        (JobKind::Extract, "advance_sf_cursor") => {
            let report = control_pin::<er_dag::Plan<plans::ExtractReport>>(ctx, 0)?;
            completed(control::AdvanceSfCursor.run(ctx, (report,)).await?)
        }
        (kind, task) => Err(er_dag::TaskError::Failed(er_errors::ErError::precondition(
            format!(
                "the dispatcher does not yet run control task '{task}' of kind '{}' — the \
                 remaining control bodies arrive with the rest of Phase 3",
                kind.as_str()
            ),
        ))),
    }
}

/// Rehydrate the i-th positional input pin of a CONTROL task.
///
/// The same `input.pins` array a pod task reads — a control body's upstream is
/// a durable output like any other, and `register_model` consuming `train`'s
/// `TrainedModel` plan is exactly that.
fn control_pin<T: er_dag::DurableOutput>(
    ctx: &er_dag::ControlCtx<'_, PgClient>,
    index: usize,
) -> Result<T, er_dag::TaskError> {
    let pins = ctx.order.input.get("pins").and_then(|p| p.as_array());
    let Some(v) = pins.and_then(|p| p.get(index)) else {
        return Err(er_dag::TaskError::Failed(er_errors::ErError::precondition(
            format!("control input pin {index} is missing from the work order"),
        )));
    };
    T::rehydrate(v).map_err(|e| {
        er_dag::TaskError::Failed(er_errors::ErError::precondition(format!(
            "control input pin {index} is not the declared shape: {e}"
        )))
    })
}

/// Run one pod task body by name — the verb's runtime dispatch (§6.3 step 5):
/// rehydrate the positional inputs, run exactly one try with no retry, backoff
/// or timeout of its own, serialize the durable output.
///
/// Every kind in [`JobKind::ALL`] has a body for every node of its DAG, which
/// `tests/dag_task_coverage.rs` is what proves — the fallback arm's refusal is
/// now reachable only by a task id no DAG registers. This doc comment used to
/// say "Phase 2 runs the maintenance kinds; every other body still refuses",
/// and it had become false while sitting detached above `run_control_task`,
/// where it documented the wrong function.
///
/// # Errors
/// The task's own classified failure, or a malformed input reference.
pub fn run_pod_task(
    kind: JobKind,
    task_id: &str,
    ctx: &mut er_dag::TaskCtx<'_, Session>,
) -> Result<PodTaskRun, er_dag::TaskError> {
    use er_dag::Task as _;
    match (kind, task_id) {
        (
            JobKind::LakeMaintain | JobKind::LakeMigrate | JobKind::Train | JobKind::Profile,
            "reconcile_schema",
        ) => completed(tasks::ReconcileSchema.run(ctx, ())?),
        (JobKind::LakeMaintain, "maintain") => {
            let schema = pin::<er_dag::Plan<plans::SchemaReconciled>>(ctx, 0)?;
            completed(tasks::Maintain.run(ctx, (schema,))?)
        }
        // `apply_corrections`: init, apply_staged and reconcile in pods, with
        // drain_actions and settle_actions as the control halves above.
        (JobKind::Provision | JobKind::DatasetProvision, "lake_init") => {
            let created = pin::<er_dag::Plan<plans::CatalogCreated>>(ctx, 0)?;
            completed(tasks::LakeInit.run(ctx, (created,))?)
        }
        (JobKind::ApplyCorrections, "init") => {
            let drained = pin::<er_dag::Plan<plans::DrainedActions>>(ctx, 0)?;
            completed(tasks::CorrectionsInit.run(ctx, (drained,))?)
        }
        (JobKind::ApplyCorrections, "write_back_scan") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let applied = pin::<er_dag::Plan<plans::StagedApplied>>(ctx, 1)?;
            let assembled = pin::<er_dag::LakeRef<edges::Assembled>>(ctx, 2)?;
            completed(tasks::WriteBackScan.run(ctx, (plan, applied, assembled))?)
        }
        (JobKind::ApplyCorrections, "apply_staged") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let drained = pin::<er_dag::Plan<plans::DrainedActions>>(ctx, 1)?;
            completed(tasks::ApplyStaged.run(ctx, (plan, drained))?)
        }
        (JobKind::ApplyCorrections, "reconcile") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let applied = pin::<er_dag::Plan<plans::StagedApplied>>(ctx, 1)?;
            completed(tasks::CorrectionsReconcile.run(ctx, (plan, applied))?)
        }
        (JobKind::Train, "train") => {
            let schema = pin::<er_dag::Plan<plans::SchemaReconciled>>(ctx, 0)?;
            completed(tasks::Train.run(ctx, (schema,))?)
        }
        (JobKind::Profile, "profile") => {
            let schema = pin::<er_dag::Plan<plans::SchemaReconciled>>(ctx, 0)?;
            completed(tasks::ProfileCorpus.run(ctx, (schema,))?)
        }
        (JobKind::Extract, "extract") => completed(tasks::ExtractPull.run(ctx, ())?),
        (JobKind::AiReview, "adjudicate") => {
            let plan = pin::<er_dag::Plan<crate::ai_review::AiReviewPlan>>(ctx, 0)?;
            completed(tasks::AdjudicatePairs.run(ctx, (plan,))?)
        }
        (JobKind::Export, "export") => completed(tasks::ExportResults.run(ctx, ())?),
        (JobKind::Deliver, "stage_delivery") => {
            let plan = pin::<er_dag::Plan<crate::result_delivery::DeliveryPlan>>(ctx, 0)?;
            completed(tasks::StageDelivery.run(ctx, (plan,))?)
        }
        (JobKind::MergePreview, "materialize_previews") => {
            completed(tasks::MaterializePreviews.run(ctx, ())?)
        }
        // The pipeline stages (§11 Phase 3). Each rehydrates its upstream
        // references POSITIONALLY, in the order the DAG wired them — which is
        // what the typed `Input` tuples make checkable at compile time.
        (JobKind::RunAllFull | JobKind::RunAllIncremental, "init") => {
            completed(tasks::Init.run(ctx, ())?)
        }
        (JobKind::RunAllFull | JobKind::RunAllIncremental, "ingest") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            completed(tasks::Ingest.run(ctx, (plan,))?)
        }
        (JobKind::RunAllFull | JobKind::RunAllIncremental, "standardize") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let landed = pin::<er_dag::LakeRef<edges::Landed>>(ctx, 1)?;
            completed(tasks::Standardize.run(ctx, (plan, landed))?)
        }
        (JobKind::RunAllFull | JobKind::RunAllIncremental, "match") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let std = pin::<er_dag::LakeRef<edges::Standardized>>(ctx, 1)?;
            completed(tasks::Match.run(ctx, (plan, std))?)
        }
        (JobKind::RunAllFull | JobKind::RunAllIncremental, "reconcile") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let scored = pin::<er_dag::LakeRef<edges::Scored>>(ctx, 1)?;
            completed(tasks::Reconcile.run(ctx, (plan, scored))?)
        }
        // `assemble` is the SAME stage for a run and a correction pass: both
        // hand it a `Resolved` partition and ask for golden records, reviews,
        // metrics and quality over it.
        (
            JobKind::RunAllFull
            | JobKind::RunAllIncremental
            | JobKind::Correct
            | JobKind::ApplyCorrections,
            "golden",
        ) => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let ents = pin::<er_dag::LakeRef<edges::Resolved>>(ctx, 1)?;
            completed(tasks::GenerateGolden.run(ctx, (plan, ents))?)
        }
        // `assemble` is the SAME stage for a run and a correction pass: both
        // hand it a `Resolved` partition and ask for golden records, reviews,
        // metrics and quality over it.
        (
            JobKind::RunAllFull
            | JobKind::RunAllIncremental
            | JobKind::Correct
            | JobKind::ApplyCorrections,
            "assemble",
        ) => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            let ents = pin::<er_dag::LakeRef<edges::Golden>>(ctx, 1)?;
            completed(tasks::Assemble.run(ctx, (plan, ents))?)
        }
        // The teardown takes NO input: it fires on whatever its upstreams did,
        // including an `init` that failed before publishing a plan (§4.3).
        (
            JobKind::RunAllFull
            | JobKind::RunAllIncremental
            | JobKind::Correct
            | JobKind::ApplyCorrections,
            "finish",
        ) => completed(tasks::Finish.run(ctx, ())?),
        // `correct` shares `init` (which branches on the kind) with `run_all`;
        // only its reconcile differs.
        (JobKind::Correct, "init") => completed(tasks::Init.run(ctx, ())?),
        (JobKind::Correct, "reconcile") => {
            let plan = pin::<er_dag::Plan<plans::RunPlan>>(ctx, 0)?;
            completed(tasks::CorrectReconcile.run(ctx, (plan,))?)
        }

        (kind, task) => Err(er_dag::TaskError::Failed(er_errors::ErError::precondition(
            format!(
                "the executor does not yet run task '{task}' of kind '{}' — its body arrives \
                 with the remaining Phase 3 kinds of batch-orchestration-design.md",
                kind.as_str()
            ),
        ))),
    }
}

fn run_all() -> Dag {
    let mut d = Builder::new(JobKind::RunAllFull.dag_name());
    let plan = d.source::<Init>();
    let raw = d.then::<Ingest>((plan,));
    let std = d.then::<Standardize>((plan, raw));
    let scored = d.then::<Match>((plan, std));
    let ents = d.then::<Reconcile>((plan, scored));
    let golden = d.then::<GenerateGolden>((plan, ents));
    let done = d.then::<Assemble>((plan, golden));
    d.epilogue::<Finish>(&[done.id()], TriggerRule::AllTerminal);
    d.build().expect("the run_all DAG assembles")
}

fn correct() -> Dag {
    let mut d = Builder::new(JobKind::Correct.dag_name());
    let plan = d.source::<Init>();
    let ents = d.then::<CorrectReconcile>((plan,));
    let golden = d.then::<GenerateGolden>((plan, ents));
    let done = d.then::<Assemble>((plan, golden));
    d.epilogue::<Finish>(&[done.id()], TriggerRule::AllTerminal);
    d.build().expect("the correct DAG assembles")
}

fn train() -> Dag {
    let mut d = Builder::new(JobKind::Train.dag_name());
    let schema = d.source::<ReconcileSchema>();
    let model = d.then::<Train>((schema,));
    let _ = d.control::<RegisterModel>((model,));
    d.build().expect("the train DAG assembles")
}

fn lake_maintain() -> Dag {
    let mut d = Builder::new(JobKind::LakeMaintain.dag_name());
    let schema = d.source::<ReconcileSchema>();
    let _ = d.then::<Maintain>((schema,));
    d.build().expect("the lake_maintain DAG assembles")
}

/// Profile one corpus stage. A single task, like `lake_maintain`: the profile is
/// read-mostly and its only write is its own three relations, so there is
/// nothing to fan out and no downstream task to hand an edge to.
fn profile() -> Dag {
    let mut d = Builder::new(JobKind::Profile.dag_name());
    let schema = d.source::<ReconcileSchema>();
    let _ = d.then::<ProfileCorpus>((schema,));
    d.build().expect("the profile DAG assembles")
}

fn lake_migrate() -> Dag {
    let mut d = Builder::new(JobKind::LakeMigrate.dag_name());
    // The reconcile IS the work (§3.5).
    let _ = d.source::<ReconcileSchema>();
    d.build().expect("the lake_migrate DAG assembles")
}

fn provision() -> Dag {
    let mut d = Builder::new(JobKind::Provision.dag_name());
    let catalog = d.control::<CreateCatalog>(());
    let lake = d.then::<LakeInit>((catalog,));
    let _ = d.control::<Activate>((lake,));
    d.build().expect("the provision DAG assembles")
}

fn dataset_provision() -> Dag {
    // The provision shape, re-ledgered per dataset. CreateCatalog is
    // idempotent on the org's existing metadata database; the dataset's own
    // catalog (a METADATA_SCHEMA inside it, or a local file) is created by the
    // lake's first attach inside LakeInit.
    let mut d = Builder::new(JobKind::DatasetProvision.dag_name());
    let catalog = d.control::<CreateCatalog>(());
    let lake = d.then::<LakeInit>((catalog,));
    let _ = d.control::<Activate>((lake,));
    d.build().expect("the dataset_provision DAG assembles")
}

fn apply_corrections() -> Dag {
    let mut d = Builder::new(JobKind::ApplyCorrections.dag_name());
    let drained = d.control::<DrainActions>(());
    let plan = d.then::<CorrectionsInit>((drained,));
    // `drained` is a DIRECT upstream of `apply_staged`, not just a transitive
    // one through `init`. `compose_input` pins direct upstreams only, so the
    // drained payloads had no route to the pod that applies them (#760) —
    // `init`'s `RunPlan` does not carry them and was never going to.
    let applied = d.then::<ApplyStaged>((plan, drained));
    let ents = d.then::<CorrectionsReconcile>((plan, applied));
    let golden = d.then::<GenerateGolden>((plan, ents));
    let done = d.then::<Assemble>((plan, golden));
    // `settle_actions` takes the APPLIED receipt, not just the drained set:
    // `apply_staged` derives pair labels and review resolutions that only
    // Postgres can store, and a pod cannot store them (§6.4). It also takes
    // `done` so the actions are marked applied only once the whole pass
    // succeeded — a correction marked applied over a failed reconcile would
    // be unrecoverable, since nothing would re-drain it.
    let settled = d.control::<SettleActions>((applied, done));
    // The write-back is its own branch, PARALLEL to `settle_actions` rather
    // than upstream of it. Putting it in between would make marking the
    // actions applied depend on a webhook scan, so a reporting problem would
    // re-apply corrections on the next pass — the opposite of the best-effort
    // bargain O4 has always had. Both tasks swallow their own failures and
    // return `Done`, because the job's outcome comes from its non-teardown
    // leaves and neither of these may fail a pass whose work is committed.
    let scanned = d.then::<WriteBackScan>((plan, applied, done));
    let emitted = d.control::<EmitWriteBack>((scanned,));
    d.epilogue::<Finish>(&[settled.id(), emitted.id()], TriggerRule::AllTerminal);
    d.build().expect("the apply_corrections DAG assembles")
}

/// Pull one sObject from Salesforce and publish it as a delivery: the pod
/// stages the CSV, the control half enqueues the ingest run and advances the
/// watermark. No `reconcile_schema` source — the stage never opens the lake,
/// and the `run_all_incremental` it enqueues reconciles on its own `init`.
fn extract() -> Dag {
    let mut d = Builder::new(JobKind::Extract.dag_name());
    let pulled = d.source::<ExtractPull>();
    let _ = d.control::<AdvanceSfCursor>((pulled,));
    d.build().expect("the extract DAG assembles")
}

/// Build Salesforce merge previews from a dataset's results (#993): one
/// read-only pod task over a pinned snapshot, then the control half that
/// publishes and moves the checkpoint. No `reconcile_schema`: it only reads.
fn merge_preview() -> Dag {
    let mut d = Builder::new(JobKind::MergePreview.dag_name());
    let built = d.source::<MaterializePreviews>();
    let _ = d.control::<PublishPreviews>((built,));
    d.build().expect("the merge_preview DAG assembles")
}

/// Apply approved merge previews to Salesforce (#995): one control task.
fn merge_apply() -> Dag {
    let mut d = Builder::new(JobKind::MergeApply.dag_name());
    let _ = d.control::<ApplyMerges>(());
    d.build().expect("the merge_apply DAG assembles")
}

/// Convert approved Leads (#520): one control task.
fn lead_convert() -> Dag {
    let mut d = Builder::new(JobKind::LeadConvert.dag_name());
    let _ = d.control::<ConvertLeads>(());
    d.build().expect("the lead_convert DAG assembles")
}

/// Apply approved upserts (#998): one control task.
fn upsert_apply() -> Dag {
    let mut d = Builder::new(JobKind::UpsertApply.dag_name());
    let _ = d.control::<ApplyUpserts>(());
    d.build().expect("the upsert_apply DAG assembles")
}

/// Drop a dataset's lake and data after the grace period (#544).
fn dataset_purge() -> Dag {
    let mut d = Builder::new(JobKind::DatasetPurge.dag_name());
    let _ = d.control::<PurgeDataset>(());
    d.build().expect("the dataset_purge DAG assembles")
}

/// Drop every dataset of an org, its workspace and its catalog database (#544).
fn org_purge() -> Dag {
    let mut d = Builder::new(JobKind::OrgPurge.dag_name());
    let _ = d.control::<PurgeOrg>(());
    d.build().expect("the org_purge DAG assembles")
}

/// Undo applied merges (#996): one control task.
fn merge_restore() -> Dag {
    let mut d = Builder::new(JobKind::MergeRestore.dag_name());
    let _ = d.control::<RestoreMerges>(());
    d.build().expect("the merge_restore DAG assembles")
}

/// Export a dataset's results at a pinned snapshot (#1230). One read-only pod
/// task: no `reconcile_schema`, because an export reads and must not migrate.
fn export() -> Dag {
    let mut d = Builder::new(JobKind::Export.dag_name());
    let _ = d.source::<ExportResults>();
    d.build().expect("the export DAG assembles")
}

/// Deliver a run's results to a destination (#1607): Postgres before and
/// after, the lake read and the write to the customer's storage in the pod
/// between. Read-only on the lake, so no `reconcile_schema`.
fn deliver() -> Dag {
    let mut d = Builder::new(JobKind::Deliver.dag_name());
    // Postgres, the lake (staging under the tenant's area), the customer's
    // account (the connector), Postgres (#1848).
    let plan = d.control::<PrepareDelivery>(());
    let staged = d.then::<StageDelivery>((plan,));
    let report = d.control::<PushDelivery>((plan, staged));
    let _ = d.control::<SettleDelivery>((plan, report));
    d.build().expect("the deliver DAG assembles")
}

fn ai_review() -> Dag {
    let mut d = Builder::new(JobKind::AiReview.dag_name());
    // Postgres before and after; the lake read and the model calls in the pod
    // between, which is where the key is handed over (#1613).
    let plan = d.control::<PrepareAiReview>(());
    let judged = d.then::<AdjudicatePairs>((plan,));
    let _ = d.control::<SettleAiReview>((plan, judged));
    d.build().expect("the ai_review DAG assembles")
}

fn apply_approved() -> Dag {
    let mut d = Builder::new(JobKind::ApplyApproved.dag_name());
    // Reads tags, stages actions, enqueues apply_corrections; never opens a
    // lake (§3.5).
    let _ = d.control::<StageApproved>(());
    d.build().expect("the apply_approved DAG assembles")
}
