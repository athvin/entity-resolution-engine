//! `er-server exec-task` — the pod-side verb (§6.3): fetch the work order over
//! the attempt channel, verify the structural fingerprint against this
//! binary's own registry (nothing about the pipeline crosses the wire), run
//! exactly one try of the task body, and report the outcome through `finish`
//! AND the termination message — the record the watch reads when the report
//! could not land.
//!
//! Synchronous by design: the stage runs on the main thread (DuckDB is
//! synchronous), the HTTP calls ride a current-thread runtime, and the
//! heartbeat and SIGTERM handlers are plain threads. Runs OUTSIDE the server's
//! tokio runtime — `main.rs` dispatches to it before building one.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use er_dag::{CancelToken, CounterSink, TaskCtx, TaskError, WorkOrder};
use er_k8s::{TerminalRecord, TerminalState};

use crate::dags::{self, JobKind};

/// Exit 3 — `ExitCode::Precondition`: the stale-start / mismatch / unreachable
/// family (§6.3; this repo's exit table has no `ResumeRefusal`).
const EXIT_PRECONDITION: i32 = 3;
const CHANNEL_RETRY_ATTEMPTS: usize = 6;
const CHANNEL_RETRY_DELAY: Duration = Duration::from_secs(10);

pub(crate) fn transient_channel_status(status: u16) -> bool {
    status == 429 || (500..=599).contains(&status)
}

/// Retry transport faults and temporary HTTP responses; preserve an
/// authoritative response so the caller can report its refusal precisely.
fn request_with_retry(
    operation: &'static str,
    mut request: impl FnMut() -> Result<(u16, Value), String>,
    mut wait: impl FnMut(),
) -> Option<(u16, Value)> {
    for tick in 0..CHANNEL_RETRY_ATTEMPTS {
        match request() {
            Ok((status, body)) if !transient_channel_status(status) => {
                return Some((status, body));
            }
            Ok((status, _)) => {
                tracing::warn!(
                    operation,
                    tick,
                    http.response.status_code = status,
                    "the attempt channel returned a transient response"
                );
            }
            Err(error) => {
                tracing::warn!(operation, tick, %error, "the attempt channel request failed");
            }
        }
        if tick + 1 < CHANNEL_RETRY_ATTEMPTS {
            wait();
        }
    }
    None
}

fn heartbeat_fenced(misses: &mut u32, response: Result<(u16, Value), String>) -> bool {
    match response {
        Ok((200, _)) => {
            *misses = 0;
            false
        }
        Ok((status, _)) if !transient_channel_status(status) => true,
        Ok(_) | Err(_) => {
            *misses += 1;
            *misses >= 3
        }
    }
}

/// Where the attempt bearer comes from.
///
/// `File` is the projected ServiceAccount token. The task template mounts it
/// with `expirationSeconds: 3600`, and kubelet rewrites the file before it
/// expires. It is re-read on EVERY request: a runner that read it once at
/// startup presented an expired token from the 60-minute mark, every heartbeat
/// was refused, and any task longer than an hour was killed (#1449, found by
/// #558's 10M ingest). `Static` is the env fallback, a random token with no
/// expiry of its own.
#[derive(Clone, Debug)]
pub(crate) enum Credential {
    Static(String),
    File(std::path::PathBuf),
}

impl Credential {
    /// The bearer to present now.
    pub(crate) fn current(&self) -> Result<String, String> {
        match self {
            Credential::Static(token) => Ok(token.clone()),
            Credential::File(path) => std::fs::read_to_string(path)
                .map(|t| t.trim().to_string())
                .map_err(|e| format!("reading the attempt token at {}: {e}", path.display())),
        }
    }
}

/// The attempt channel's client: one current-thread runtime, one pooled
/// connection, the per-attempt bearer.
pub(crate) struct Channel {
    runtime: tokio::runtime::Runtime,
    http: reqwest::Client,
    pub(crate) base: String,
    pub(crate) credential: Credential,
}

impl Channel {
    pub(crate) fn new(base: String, credential: Credential) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("building the channel runtime: {e}"))?;
        // In-namespace traffic to er-api; redirects are refused like every
        // other client this binary builds.
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("building the channel client: {e}"))?;
        Ok(Channel {
            runtime,
            http,
            base,
            credential,
        })
    }

    fn get(&self, path: &str) -> Result<(u16, Value), String> {
        let url = format!("{}{path}", self.base);
        let token = self.credential.current()?;
        self.runtime.block_on(async {
            let resp = self
                .http
                .get(&url)
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|e| format!("GET {path}: {e}"))?;
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
        })
    }

    pub(crate) fn post(&self, path: &str, body: &Value) -> Result<(u16, Value), String> {
        let url = format!("{}{path}", self.base);
        let token = self.credential.current()?;
        self.runtime.block_on(async {
            // The workspace's reqwest carries no `json` feature; the body is
            // serialized by hand.
            let resp = self
                .http
                .post(&url)
                .bearer_auth(&token)
                .header("content-type", "application/json")
                .body(body.to_string())
                .send()
                .await
                .map_err(|e| format!("POST {path}: {e}"))?;
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
        })
    }
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Write the ≤ 4 KiB terminal record on a deliberate exit path (§6.3 step 7).
fn write_termination(record: &TerminalRecord) {
    let path = env_var("ER_TERMINATION_LOG").unwrap_or_else(|| "/dev/termination-log".to_string());
    if let Err(e) = std::fs::write(&path, record.to_capped_json()) {
        tracing::error!(path = %path, error = %e, "the termination record was not written");
    }
}

struct Args {
    attempt: String,
    expect_structural: String,
    #[expect(
        dead_code,
        reason = "segments arrive with Phase 3; the flag is the stable CLI"
    )]
    through: Option<String>,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut attempt = None;
    let mut expect = None;
    let mut through = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--attempt" => attempt = Some(it.next().ok_or("--attempt needs a value")?.clone()),
            "--expect-structural" => {
                expect = Some(
                    it.next()
                        .ok_or("--expect-structural needs a value")?
                        .clone(),
                );
            }
            "--through" => through = Some(it.next().ok_or("--through needs a value")?.clone()),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(Args {
        attempt: attempt.ok_or("--attempt is required")?,
        expect_structural: expect.ok_or("--expect-structural is required")?,
        through,
    })
}

/// The verb. Returns the process exit code (the er-errors table: 0/1/2/3/10).
#[must_use]
pub fn run(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(code) => code,
        Err(message) => {
            tracing::error!(error = %message, "the task verb failed");
            EXIT_PRECONDITION
        }
    }
}

#[expect(clippy::too_many_lines, reason = "the §6.3 steps, in order, one place")]
fn run_inner(args: &[String]) -> Result<i32, String> {
    let args = parse_args(args)?;
    let base = env_var("ER_CONTROL_URL").ok_or("ER_CONTROL_URL is required")?;
    let credential = match env_var("ER_ATTEMPT_TOKEN_FILE") {
        Some(path) => {
            let credential = Credential::File(path.into());
            // Read once up front so a missing volume still fails at startup.
            credential.current()?;
            credential
        }
        None => Credential::Static(env_var("ER_ATTEMPT_TOKEN").ok_or(
            "no attempt credential: set ER_ATTEMPT_TOKEN_FILE (the projected volume) or \
             ER_ATTEMPT_TOKEN",
        )?),
    };
    let channel = Channel::new(base, credential)?;
    let attempt = args.attempt.clone();

    // Step 1: fetch the work order with a bounded six-attempt patience window
    // while the API may be rolling. Unreachable → control_plane_unreachable,
    // exit 3; the watch charges a launch, not a try.
    let order_response = request_with_retry(
        "work order",
        || channel.get(&format!("/v1/internal/attempts/{attempt}")),
        || std::thread::sleep(CHANNEL_RETRY_DELAY),
    );
    let Some((status, order_body)) = order_response else {
        write_termination(&TerminalRecord {
            v: 1,
            attempt: attempt.clone(),
            state: TerminalState::Failed,
            exit: EXIT_PRECONDITION,
            error_class: None,
            termination_reason: Some("control_plane_unreachable".into()),
            detail: Some("the work order remained unavailable after six attempts".into()),
            output: None,
            snapshot_start: None,
            snapshot_end: None,
            counters: None,
        });
        return Ok(EXIT_PRECONDITION);
    };
    if status != 200 {
        let detail = order_body["detail"].as_str().unwrap_or("").to_string();
        write_termination(&TerminalRecord {
            v: 1,
            attempt: attempt.clone(),
            state: TerminalState::Failed,
            exit: EXIT_PRECONDITION,
            error_class: None,
            termination_reason: Some("stale_start".into()),
            detail: Some(format!("work order refused ({status}): {detail}")),
            output: None,
            snapshot_start: None,
            snapshot_end: None,
            counters: None,
        });
        tracing::error!(http.response.status_code = status, detail = %detail, "the work order was refused");
        return Ok(EXIT_PRECONDITION);
    }

    // Step 2: the binary's OWN registry decides the graph; nothing about the
    // pipeline crossed the wire. A stale image refuses to run a graph it does
    // not have.
    let kind_str = order_body["kind"].as_str().unwrap_or_default().to_string();
    let Some(kind) = JobKind::parse(&kind_str) else {
        return Err(format!("the work order names unknown kind '{kind_str}'"));
    };
    let dag = dags::dag_for(kind);
    if dag.structural_fingerprint != args.expect_structural {
        write_termination(&TerminalRecord {
            v: 1,
            attempt: attempt.clone(),
            state: TerminalState::Failed,
            exit: EXIT_PRECONDITION,
            error_class: None,
            termination_reason: Some("structural_mismatch".into()),
            detail: Some(format!(
                "this image compiles '{}' as {} but the launch expected {}",
                kind.dag_name(),
                dag.structural_fingerprint,
                args.expect_structural
            )),
            output: None,
            snapshot_start: None,
            snapshot_end: None,
            counters: None,
        });
        return Ok(EXIT_PRECONDITION);
    }

    let task_id = order_body["task_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let order = WorkOrder {
        org_id: order_body["org_id"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        dataset_id: order_body["dataset_id"].as_str().map(str::to_string),
        job_id: order_body["job_id"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        run_id: order_body["run_id"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        task_id: task_id.clone(),
        kind: kind_str.clone(),
        try_number: order_body["try_number"].as_i64().unwrap_or(1),
        resource_class: order_body["resource_class"].as_str().map(str::to_string),
        segment: order_body["segment"].as_str().map(str::to_string),
        input: order_body["input"].clone(),
        params: order_body["params"].clone(),
        lake_env: order_body["lake_env"].clone(),
        drop_root: order_body["drop_root"].as_str().map(str::to_string),
        models: order_body["models"].clone(),
        labels: order_body["labels"].clone(),
        connection: order_body["connection"].clone(),
    };

    // Step 3: report start. The body carries this pod's identity for the
    // fallback-token path; under the projected token the server IGNORES it and
    // records the identity from the verified claims instead (§6.3 step 3), so
    // what is sent here is advisory, never authority.
    let pod_uid = env_var("ER_POD_UID").unwrap_or_else(|| format!("pod-{attempt}"));
    let start = json!({
        "k8s_job_name": env_var("ER_K8S_JOB_NAME").unwrap_or_else(|| er_k8s::job_name(&attempt, 1)),
        "pod_uid": pod_uid,
        "pod_name": env_var("ER_POD_NAME"),
        "node_name": env_var("ER_NODE_NAME"),
        "image_digest": env_var("ER_IMAGE_DIGEST"),
    });
    match request_with_retry(
        "start",
        || channel.post(&format!("/v1/internal/attempts/{attempt}/start"), &start),
        || std::thread::sleep(CHANNEL_RETRY_DELAY),
    ) {
        Some((200, _)) => {}
        Some((status, body)) => {
            let detail = body["detail"].as_str().unwrap_or("").to_string();
            write_termination(&TerminalRecord {
                v: 1,
                attempt: attempt.clone(),
                state: TerminalState::Failed,
                exit: EXIT_PRECONDITION,
                error_class: None,
                termination_reason: Some("stale_start".into()),
                detail: Some(format!("start refused ({status}): {detail}")),
                output: None,
                snapshot_start: None,
                snapshot_end: None,
                counters: None,
            });
            tracing::warn!(http.response.status_code = status, detail = %detail, "the start was stale");
            return Ok(EXIT_PRECONDITION);
        }
        None => {
            write_termination(&TerminalRecord {
                v: 1,
                attempt: attempt.clone(),
                state: TerminalState::Failed,
                exit: EXIT_PRECONDITION,
                error_class: None,
                termination_reason: Some("control_plane_unreachable".into()),
                detail: Some("the start remained unavailable after six attempts".into()),
                output: None,
                snapshot_start: None,
                snapshot_end: None,
                counters: None,
            });
            return Ok(EXIT_PRECONDITION);
        }
    }

    // The fence and the heartbeat thread (§6.3 steps 3/6).
    let fence = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let counters = Arc::new(CounterSink::default());
    let cancel = Arc::new(CancelToken::default());
    // SIGTERM: cooperative; the engine-level DuckDB interrupt arrives with
    // Phase 3's long stages (§5.6).
    let sigterm = Arc::new(AtomicBool::new(false));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&sigterm));

    let heartbeat = {
        let fence = Arc::clone(&fence);
        let done = Arc::clone(&done);
        let counters = Arc::clone(&counters);
        let base = channel.base.clone();
        let credential = channel.credential.clone();
        let attempt = attempt.clone();
        let pod_uid = pod_uid.clone();
        std::thread::spawn(move || {
            let Ok(hb) = Channel::new(base, credential) else {
                return;
            };
            let mut misses = 0u32;
            loop {
                // 30 s in 1 s slices so the thread exits promptly when done.
                for _ in 0..30 {
                    if done.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                let body = json!({ "pod_uid": pod_uid, "counters": counters.snapshot() });
                if heartbeat_fenced(
                    &mut misses,
                    hb.post(&format!("/v1/internal/attempts/{attempt}/heartbeat"), &body),
                ) {
                    // A 409 (or another authoritative refusal) fences now;
                    // transient failures need three consecutive misses.
                    fence.store(true, Ordering::SeqCst);
                    return;
                }
            }
        })
    };

    // Remote selection is operator-owned and happens before any embedded lake
    // opens. Both paths settle through the same heartbeat and finish channel.
    let (result, snapshot_end) = if let Some(policy) =
        crate::duckfleet_tasks::selected(kind, &task_id, env_var)
    {
        let journal = crate::duckfleet_tasks::Owner {
            channel: &channel,
            attempt: &attempt,
            pod_uid: &pod_uid,
        };
        match crate::duckfleet_tasks::run(&order, &journal, &policy, &fence, &sigterm) {
            Ok((result, snapshot)) => (Ok(result), snapshot),
            Err(error) => (Err(error), None),
        }
    } else {
        let result = (|| {
            let session = open_order_session(&order)
                .map_err(|message| TaskError::Failed(er_errors::ErError::stage_failure(message)))?;
            let mut ctx = TaskCtx {
                order: &order,
                session: &session,
                counters: &counters,
                fence: &fence,
                cancel: &cancel,
            };
            if sigterm.load(Ordering::SeqCst) {
                cancel.cancel();
            }
            // A lake-writing task records its statement executions under its task
            // id, which the cost roll-up shares the attempt's spend across
            // (#1330). A read-only task records nothing: the drain is a write.
            let writes_lake = dags::dag_for(kind)
                .nodes
                .iter()
                .any(|n| n.task_id == task_id && n.writes_lake);
            let result = if writes_lake {
                er_cli::with_recorded_executions(&session, &order.run_id, &task_id, || {
                    dags::run_pod_task(kind, &task_id, &mut ctx)
                })
            } else {
                dags::run_pod_task(kind, &task_id, &mut ctx)
            };
            Ok((result, session.latest_snapshot_version().ok()))
        })();
        match result {
            Ok(pair) => pair,
            Err(error) => (Err(error), None),
        }
    };
    done.store(true, Ordering::SeqCst);
    let _ = heartbeat.join();

    // Step 6: the fence check before the last write-back. The Phase 2 bodies
    // are idempotent whole-task commits, so the fence here refuses the REPORT:
    // a fenced pod must not post a verdict another try may already own.
    if fence.load(Ordering::SeqCst) {
        let record = TerminalRecord {
            v: 1,
            attempt: attempt.clone(),
            state: TerminalState::Interrupted,
            exit: EXIT_PRECONDITION,
            error_class: None,
            termination_reason: Some("fenced".into()),
            detail: Some("the heartbeat lost the row; no verdict posted".into()),
            output: None,
            snapshot_start: None,
            snapshot_end,
            counters: counters.snapshot(),
        };
        write_termination(&record);
        return Ok(EXIT_PRECONDITION);
    }
    if sigterm.load(Ordering::SeqCst) && result.is_err() {
        // An error under SIGTERM is an interruption, not a verdict (§5.6): the
        // watch decides from the platform's evidence.
        let record = TerminalRecord {
            v: 1,
            attempt: attempt.clone(),
            state: TerminalState::Interrupted,
            exit: EXIT_PRECONDITION,
            error_class: None,
            termination_reason: Some("sigterm".into()),
            detail: None,
            output: None,
            snapshot_start: None,
            snapshot_end,
            counters: counters.snapshot(),
        };
        let _ = channel.post(
            &format!("/v1/internal/attempts/{attempt}/finish"),
            &json!({
                "state": "interrupted",
                "pod_uid": pod_uid,
                "termination_reason": "sigterm",
                "counters": counters.snapshot(),
            }),
        );
        write_termination(&record);
        return Ok(EXIT_PRECONDITION);
    }

    // Step 7: the terminal report, to the channel AND the termination message.
    match result {
        Ok(run) => {
            let exit = if run.outcome == "no_op" { 10 } else { 0 };
            let finish = json!({
                "state": if run.skipped { "skipped" } else { "succeeded" },
                "pod_uid": pod_uid,
                "outcome": run.outcome,
                "output": run.output,
                "counters": run.counters,
                "snapshot_end": snapshot_end,
                "exit_code": exit,
            });
            // `check-kind` phase 7's fault (#814): with ER_PROBE_FAULTS naming
            // `drop_finish`, the pod reports nothing and leaves the verdict to
            // its termination record — the path the watch's `ApplyRecord` row
            // exists for, which no other phase reaches. The chart sets it only
            // for that phase, on kind; it is empty everywhere else.
            let posted = if env_var("ER_PROBE_FAULTS")
                .is_some_and(|f| f.split(',').any(|f| f == "drop_finish"))
            {
                tracing::warn!("probe fault drop_finish: the finish is deliberately not posted");
                Err("probe fault drop_finish".to_string())
            } else {
                channel.post(&format!("/v1/internal/attempts/{attempt}/finish"), &finish)
            };
            if let Err(e) = &posted {
                tracing::warn!(error = %e, "the finish was not posted; the termination record carries the verdict");
            }
            write_termination(&TerminalRecord {
                v: 1,
                attempt,
                state: if run.skipped {
                    TerminalState::Skipped
                } else {
                    TerminalState::Succeeded
                },
                exit,
                error_class: None,
                termination_reason: None,
                detail: None,
                output: Some(run.output),
                snapshot_start: None,
                snapshot_end,
                counters: run.counters,
            });
            Ok(exit)
        }
        Err(TaskError::Skip) => {
            let finish = json!({
                "state": "skipped",
                "pod_uid": pod_uid,
                "outcome": "done",
                "snapshot_end": snapshot_end,
                "exit_code": 0,
            });
            let _ = channel.post(&format!("/v1/internal/attempts/{attempt}/finish"), &finish);
            write_termination(&TerminalRecord {
                v: 1,
                attempt,
                state: TerminalState::Skipped,
                exit: 0,
                error_class: None,
                termination_reason: None,
                detail: None,
                output: None,
                snapshot_start: None,
                snapshot_end,
                counters: counters.snapshot(),
            });
            Ok(0)
        }
        Err(TaskError::Failed(err)) => {
            let class = err.classify();
            let exit = err.code();
            let detail = crate::errfmt::chain(&err);
            let finish = json!({
                "state": "failed",
                "pod_uid": pod_uid,
                "error_class": class.as_str(),
                "error_detail": detail,
                "exit_code": exit,
                "counters": counters.snapshot(),
            });
            let _ = channel.post(&format!("/v1/internal/attempts/{attempt}/finish"), &finish);
            write_termination(&TerminalRecord {
                v: 1,
                attempt,
                state: TerminalState::Failed,
                exit,
                error_class: Some(class.as_str().to_string()),
                termination_reason: None,
                detail: Some(detail.clone()),
                output: None,
                snapshot_start: None,
                snapshot_end,
                counters: counters.snapshot(),
            });
            tracing::error!(er.error_class = %class.as_str(), detail = %detail, "the task failed");
            Ok(exit)
        }
    }
}

/// The DuckDB memory limit a task's session gets, from the class's
/// `ER_DUCKDB_MEMORY_LIMIT` (#558).
///
/// The class limit is sized for SQL stages, where DuckDB is the process's
/// memory. `reconcile` is not one of those. It builds the clusters in Rust:
/// every record key twice, the edges, the clusters and one lifecycle event per
/// record. At 10M records that heap plus an 18GB DuckDB buffer pool overran
/// class L's 26Gi container, and the pod was OOMKilled 53 s in, after match
/// and standardize had passed. Reconcile's DuckDB gets a third of the class
/// limit, and the rest is left to the heap it actually needs.
fn duckdb_memory_for(task_id: &str, class_limit: &str) -> String {
    const RUST_HEAVY: &[(&str, u64)] = &[("reconcile", 3)];
    let Some((_, divisor)) = RUST_HEAVY.iter().find(|(t, _)| *t == task_id) else {
        return class_limit.to_string();
    };
    let trimmed = class_limit.trim();
    let split = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    let (number, unit) = trimmed.split_at(split);
    match number.parse::<u64>() {
        // Down a unit (GB to MB) so a 3-way split of "8GB" is still exact
        // enough: 2730MB, not 2GB.
        Ok(n) if unit.trim().eq_ignore_ascii_case("GB") => {
            format!("{}MB", n * 1000 / divisor)
        }
        Ok(n) if unit.trim().eq_ignore_ascii_case("GiB") => {
            format!("{}MiB", n * 1024 / divisor)
        }
        Ok(n) if !unit.trim().is_empty() => format!("{}{}", n / divisor, unit.trim()),
        // A shape this does not understand keeps the class limit rather than
        // guessing a smaller one.
        _ => class_limit.to_string(),
    }
}

/// The lake session from the work order's tenant env plus the class's resource
/// settings (`ER_DUCKDB_THREADS` / `ER_DUCKDB_MEMORY_LIMIT` from the pod env —
/// the same template operation as `requests.cpu`, §6.2), subject to the §9.3
/// determinism gate those fixtures now hold open.
fn open_order_session(order: &WorkOrder) -> Result<dedupe_core::Session, String> {
    let catalog = order.lake_env["ER_LAKE_CATALOG"]
        .as_str()
        .ok_or("the work order's lake env is missing ER_LAKE_CATALOG")?;
    let data_path = order.lake_env["ER_LAKE_DATA_PATH"]
        .as_str()
        .ok_or("the work order's lake env is missing ER_LAKE_DATA_PATH")?;
    // A named dataset in a Postgres catalog shares its org's database and is
    // separated from the other datasets ONLY by this schema
    // (`provision::Profile::plan_dataset`). The read path (`read.rs`) and the
    // CLI already pass it; without it here a task pod attached the DEFAULT
    // dataset's metadata under this dataset's data path, and DuckLake refused
    // the mismatch, so a Postgres-mode dataset could not run a task (#1796).
    let metadata_schema = order.lake_env["ER_LAKE_CATALOG_SCHEMA"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut options = dedupe_core::session::SessionOptions::deterministic().with_baked_extensions();
    if let Some(threads) = env_var("ER_DUCKDB_THREADS").and_then(|v| v.parse::<u32>().ok()) {
        options = options.with_threads(threads);
    }
    if let Some(limit) = env_var("ER_DUCKDB_MEMORY_LIMIT") {
        options = options.with_memory_limit(duckdb_memory_for(&order.task_id, &limit));
    }
    let mut session = dedupe_core::Session::open_in_memory(options)
        .map_err(|e| format!("open session: {e:#}"))?;
    session
        .attach_ducklake(&dedupe_core::session::ducklake::DuckLakeConfig {
            metadata: catalog.to_string(),
            data_path: Some(data_path.to_string()),
            metadata_schema,
            ..dedupe_core::session::ducklake::DuckLakeConfig::default()
        })
        // The driver may echo the connection string, which carries the
        // tenant's catalog password in a pod (#1815): never let it reach the
        // task's error_detail or a log line.
        .map_err(|e| {
            crate::provision::redact_catalog_password(&format!("open lake: {e:#}"), catalog)
        })?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #558: reconcile's DuckDB takes a third of the class limit, and every
    /// other task keeps all of it.
    #[test]
    fn reconcile_leaves_the_heap_room_and_sql_stages_keep_the_class_limit() {
        assert_eq!(duckdb_memory_for("reconcile", "18GB"), "6000MB");
        assert_eq!(duckdb_memory_for("reconcile", "8GiB"), "2730MiB");
        assert_eq!(duckdb_memory_for("reconcile", "6000MB"), "2000MB");
        assert_eq!(duckdb_memory_for("standardize", "18GB"), "18GB");
        assert_eq!(duckdb_memory_for("match", "18GB"), "18GB");
        assert_eq!(duckdb_memory_for("reconcile", "lots"), "lots");
    }

    #[test]
    fn transient_channel_responses_retry_but_conflict_is_terminal() {
        let mut responses = [
            Ok((500, Value::Null)),
            Ok((503, Value::Null)),
            Ok((200, json!({ "ok": true }))),
        ]
        .into_iter();
        let mut waits = 0;
        let result = request_with_retry(
            "test",
            || responses.next().expect("request budget"),
            || waits += 1,
        );
        assert_eq!(result, Some((200, json!({ "ok": true }))));
        assert_eq!(waits, 2);

        let mut calls = 0;
        let result = request_with_retry(
            "test",
            || {
                calls += 1;
                Ok((409, json!({ "detail": "fenced" })))
            },
            || panic!("a conflict must not be retried"),
        );
        assert_eq!(result, Some((409, json!({ "detail": "fenced" }))));
        assert_eq!(calls, 1);
    }

    #[test]
    fn transient_channel_exhaustion_is_bounded() {
        let mut calls = 0;
        let mut waits = 0;
        let result = request_with_retry(
            "test",
            || {
                calls += 1;
                Ok((503, Value::Null))
            },
            || waits += 1,
        );
        assert_eq!(result, None);
        assert_eq!(calls, CHANNEL_RETRY_ATTEMPTS);
        assert_eq!(waits, CHANNEL_RETRY_ATTEMPTS - 1);
    }

    /// #1449: a rotated projected token is the one presented next. Kubelet
    /// rewrites the file before the old token's 3600 s expiry; reading it once
    /// killed every task that ran past an hour.
    #[test]
    fn a_file_credential_presents_the_rotated_token() {
        let path = std::env::temp_dir().join(format!("er_attempt_token_{}", std::process::id()));
        std::fs::write(&path, "first-token\n").unwrap();
        let credential = super::Credential::File(path.clone());
        assert_eq!(credential.current().unwrap(), "first-token");
        std::fs::write(&path, "rotated-token\n").unwrap();
        assert_eq!(
            credential.current().unwrap(),
            "rotated-token",
            "the next request must carry the rotated token, not the startup one"
        );
        std::fs::remove_file(&path).unwrap();
        assert!(
            credential.current().is_err(),
            "a vanished file is a request error"
        );
        assert_eq!(
            super::Credential::Static("t".into()).current().unwrap(),
            "t"
        );
    }

    #[test]
    fn heartbeat_transient_misses_reset_on_success_and_conflict_fences_immediately() {
        let mut misses = 0;
        assert!(!heartbeat_fenced(&mut misses, Ok((500, Value::Null))));
        assert_eq!(misses, 1);
        assert!(!heartbeat_fenced(&mut misses, Ok((503, Value::Null))));
        assert_eq!(misses, 2);
        assert!(!heartbeat_fenced(&mut misses, Ok((200, Value::Null))));
        assert_eq!(misses, 0);
        assert!(!heartbeat_fenced(&mut misses, Err("timeout".into())));
        assert!(!heartbeat_fenced(&mut misses, Ok((503, Value::Null))));
        assert!(heartbeat_fenced(&mut misses, Ok((500, Value::Null))));

        let mut misses = 0;
        assert!(heartbeat_fenced(&mut misses, Ok((409, Value::Null))));
        assert_eq!(misses, 0);
    }
}
