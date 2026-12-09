//! Result delivery (#1607): a run's golden records, duplicate groups, lineage
//! and entity events, pushed to a customer's storage after every run or on a
//! cron.
//!
//! A destination is a `dataset_bindings` row in the `egress` direction (#1605):
//! which result kinds, in what format, when, and under what path template. This
//! module is what acts on one.
//!
//! ## The job
//!
//! `deliver` is a four-task DAG: Postgres, the lake, the customer's account,
//! then Postgres again.
//!
//! - `prepare_delivery` (control) resolves the binding, its S3 connection and
//!   the run, renders each kind's key, queues one journal row per kind and
//!   decides where each kind is STAGED: the export location under the
//!   tenant's own area ([`Staging`]). A kind already `sent` is dropped here,
//!   so a job that finds every kind sent does nothing at all.
//! - `stage_delivery` (pod) writes each kind's artifact from the run's
//!   snapshot with the export writer ([`crate::exports::write`]) — the same
//!   bytes a download of that export would serve — to its staging location,
//!   and nowhere else. The pod evaluates tenant SQL, so it holds no way into a
//!   customer's account (#1848).
//! - `push_delivery` (control, run by the connector) streams each staged
//!   artifact to the customer's bucket through a [`Transport`], under the one
//!   identity that may assume a customer's role.
//! - `settle_delivery` (control) journals each outcome, records a refusal on
//!   the connection's health, and emits `results.delivered` or
//!   `results.delivery_failed`.
//!
//! The run a delivery reads is a different job, so a failed delivery never
//! fails, blocks or re-runs it; the delivery job fails on its own row.
//!
//! ## Who touches the customer's account
//!
//! Only `push_delivery`, and only in the dispatcher: the connector
//! ([`crate::connector`]) claims it rather than the job loop's control pass,
//! so a long transfer never holds up dispatch. Its input location comes from
//! the PLAN, which a control task wrote, never from the pod's report — a pod
//! that could name the file to send could send another tenant's.
//!
//! ## Exactly once, and never over another delivery
//!
//! Three things make a retry safe, at three levels:
//!
//! 1. **The journal is unique per (binding, run, kind)** and a `sent` row is
//!    terminal: re-queueing it is a no-op that returns it `sent`.
//! 2. **The key names the run** — a path template must contain `{run_id}`, and
//!    `{date}` renders the run's date rather than today's, so a retry on
//!    another day renders the same key.
//! 3. **The object says which delivery wrote it.** Every object is written
//!    with its journal row's id in its metadata. Before writing, the protocol
//!    looks at the key: this delivery's own object means a previous attempt
//!    got that far (a crash after the copy), so it is finished rather than
//!    rewritten; another delivery's object is a `conflict`, and it is left
//!    exactly as it was.
//!
//! The write itself goes to `<key>.part-<delivery id>` first and is then
//! copied to the key, so the key never holds a partial object, and the copy
//! carries `If-None-Match: *` so a store that honours it refuses to replace
//! anything. The write streams: a staged artifact is read once, a part at a
//! time ([`PART_BYTES`], multipart above that), so no file is ever held in
//! memory whole, and the bytes sent are hashed on the way and must match what
//! the pod staged. A manifest goes beside it last (`<key>.manifest.json`): a
//! consumer that waits for the manifest never reads an object that is still
//! arriving.
//!
//! ## Transports
//!
//! [`Transport`] is the seam a later transport (SFTP #1015, HTTPS) implements;
//! the journal, the keys, the manifest and the protocol stay shared. S3 is the
//! first: [`S3Transport`], over the per-connection client
//! [`crate::connections::s3_client`] builds — the customer's role assumed with
//! the connection's external id, from the connector's untagged session.
//!
//! A connection that uses this system's own identity (`"identity": "host"`,
//! #1606) is refused as a destination. It exists for the operator's ingest
//! bucket; writing to a bucket with this system's identity on a tenant's say
//! is the confused deputy the external id exists to prevent.

use std::future::Future;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// The job kind.
pub const KIND: &str = "deliver";

/// The task that sends staged results into the customer's account — the one
/// control task the connector claims instead of the job loop (#1848).
pub const PUSH_TASK: &str = "push_delivery";

/// The kinds of job whose success is a run with results to deliver: each ends
/// in a `finish` task that publishes the snapshot holding them.
pub const RUN_KINDS: [&str; 4] = [
    "run_all_full",
    "run_all_incremental",
    "correct",
    "apply_corrections",
];

/// The actor a delivery the system queued is attributed to.
pub const ACTOR: &str = "result-delivery";

/// The webhook event for a run whose every kind reached a destination.
pub const EVENT_DELIVERED: &str = "results.delivered";
/// The webhook event for a delivery attempt that left a kind undelivered.
pub const EVENT_FAILED: &str = "results.delivery_failed";

/// What queued a delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// The run settled and the destination's trigger is `after_run`.
    AfterRun,
    /// The destination's cron fired.
    Schedule,
    /// A person asked, through the API: a delivery now, or a retry.
    Manual,
}

impl Trigger {
    /// The stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::AfterRun => "after_run",
            Trigger::Schedule => "schedule",
            Trigger::Manual => "manual",
        }
    }
}

/// A `deliver` job's params. The run is optional: a scheduled or hand-started
/// delivery takes the dataset's latest succeeded run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliverParams {
    pub binding_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub trigger: Trigger,
}

impl DeliverParams {
    /// Parse a job's params.
    ///
    /// # Errors
    /// Not this shape.
    pub fn from_params(params: &Value) -> Result<Self, String> {
        serde_json::from_value(params.clone()).map_err(|e| format!("invalid deliver params: {e}"))
    }

    /// The params a job carries.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Why a kind was not delivered — the journal's `error_class`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    /// The destination refused this system: the role could not be assumed,
    /// or the bucket refused the write. Also the connection's health.
    Access,
    /// A network or service failure; a retry may succeed.
    Transient,
    /// Another delivery's object holds the key. Never overwritten.
    Conflict,
    /// The run's results cannot be delivered as configured.
    Precondition,
    /// Anything else.
    Internal,
}

impl FailureClass {
    /// The stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FailureClass::Access => "access",
            FailureClass::Transient => "transient",
            FailureClass::Conflict => "conflict",
            FailureClass::Precondition => "precondition",
            FailureClass::Internal => "internal",
        }
    }
}

/// A failed step, classified, with one bounded line of detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub class: FailureClass,
    pub detail: String,
}

impl Failure {
    #[must_use]
    pub fn new(class: FailureClass, detail: impl Into<String>) -> Self {
        Self {
            class,
            detail: one_line(&detail.into()),
        }
    }
}

/// A message as one line of at most [`crate::connections::DETAIL_CAP`]
/// characters: what the journal and the connection's health show. Neither
/// ever holds row data, and S3 holds no secret for this system to leak. A
/// provider's refusal is shaped by [`crate::connections::failure_detail`]
/// first, which keeps the refused action and resource inside this bound.
#[must_use]
pub fn one_line(message: &str) -> String {
    message
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(crate::connections::DETAIL_CAP)
        .collect()
}

// ---- keys ------------------------------------------------------------------

/// The values a path template's placeholders render to.
#[derive(Debug, Clone, Copy)]
pub struct KeyVars<'a> {
    pub dataset: &'a str,
    pub kind: &'a str,
    pub run_id: &'a str,
    pub snapshot: i64,
    /// `YYYY-MM-DD`: the RUN's date, so a retry renders the same key.
    pub date: &'a str,
    pub format: &'a str,
}

/// Render a destination's path template (validated at save by
/// [`crate::bindings::path_template`]) and re-check the result: a value that
/// carried a separator or a `..` could otherwise move the key.
///
/// # Errors
/// An unknown placeholder, or a rendered key that is not a plain relative key.
pub fn render_template(template: &str, vars: &KeyVars<'_>) -> Result<String, String> {
    let snapshot = vars.snapshot.to_string();
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let close = after
            .find('}')
            .ok_or_else(|| format!("path template {template:?} has an unclosed '{{'"))?;
        let value = match &after[..close] {
            "dataset" => vars.dataset,
            "kind" => vars.kind,
            "run_id" => vars.run_id,
            "snapshot" => snapshot.as_str(),
            "date" => vars.date,
            "format" => vars.format,
            other => return Err(format!("path template placeholder {{{other}}} is unknown")),
        };
        out.push_str(value);
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    if out.starts_with('/')
        || out
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
        || out.chars().any(char::is_control)
        || out.len() > 1024
    {
        return Err(format!(
            "path template {template:?} renders {out:?}, which is not a plain relative key"
        ));
    }
    Ok(out)
}

/// The full key under a connection's prefix.
#[must_use]
pub fn object_key(prefix: &str, rendered: &str) -> String {
    let prefix = prefix.trim_start_matches('/');
    if prefix.is_empty() {
        rendered.to_string()
    } else if prefix.ends_with('/') {
        format!("{prefix}{rendered}")
    } else {
        format!("{prefix}/{rendered}")
    }
}

/// Where an attempt stages its object before the copy to `key`.
#[must_use]
pub fn part_key(key: &str, delivery_id: &str) -> String {
    format!("{key}.part-{delivery_id}")
}

/// The manifest beside an object.
#[must_use]
pub fn manifest_key(key: &str) -> String {
    format!("{key}.manifest.json")
}

/// The extension and media type of a format.
#[must_use]
pub fn content_type(format: &str) -> &'static str {
    match format {
        "csv" => "text/csv; charset=utf-8",
        "parquet" => "application/vnd.apache.parquet",
        _ => "application/x-ndjson",
    }
}

// ---- the plan between the halves -------------------------------------------

/// An S3 destination: the connection's settings, carried to the pod. None of
/// it is secret — the role is assumed with an external id, which guards
/// against the confused deputy and is shown to the customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Destination {
    pub bucket: String,
    pub prefix: String,
    pub region: String,
    pub role_arn: String,
    pub external_id: String,
}

impl S3Destination {
    /// The connection settings the shared client builder takes.
    #[must_use]
    pub fn settings(&self) -> crate::connections::S3Settings {
        crate::connections::S3Settings {
            bucket: self.bucket.clone(),
            prefix: self.prefix.clone(),
            region: self.region.clone(),
            role_arn: self.role_arn.clone(),
            external_id: self.external_id.clone(),
            host_identity: false,
        }
    }

    /// `s3://bucket/key`.
    #[must_use]
    pub fn uri(&self, key: &str) -> String {
        format!("s3://{}/{key}", self.bucket)
    }
}

/// Where a kind's artifact waits between the pod that writes it and the
/// connector that sends it: the export location under the tenant's own area
/// (#1240's [`crate::exports::artifact_location`], named `delivery-<id>`).
/// A file beside a file-system lake on EFS, or an object under an enrolled
/// org's prefix in the lake bucket, which the connector's role may read
/// (`*/exports/delivery-*`) and the lake's lifecycle rule expires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "store", rename_all = "snake_case")]
pub enum Staging {
    File { path: String },
    S3 { bucket: String, key: String },
}

impl Staging {
    /// Where delivery `delivery_id`'s artifact in `format` is staged for a
    /// dataset whose lake env is `lake_env`. `tenant_prefix` is the org's
    /// enrolled prefix, needed only for an S3 lake.
    ///
    /// # Errors
    /// A format the export writer does not produce, or a location
    /// [`crate::exports::artifact_location`] refuses.
    pub fn for_delivery(
        lake_env: &Value,
        delivery_id: &str,
        format: &str,
        tenant_prefix: Option<&str>,
    ) -> Result<Self, String> {
        let format = crate::exports::ExportFormat::parse(format)?;
        match crate::exports::artifact_location(
            lake_env,
            &format!("delivery-{delivery_id}"),
            format,
            tenant_prefix,
        )? {
            crate::exports::ArtifactLocation::File(path) => Ok(Self::File {
                path: path.to_string_lossy().into_owned(),
            }),
            crate::exports::ArtifactLocation::S3 { bucket, key } => Ok(Self::S3 { bucket, key }),
        }
    }

    /// `s3://bucket/key` or the path, for messages.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::File { path } => path.clone(),
            Self::S3 { bucket, key } => format!("s3://{bucket}/{key}"),
        }
    }
}

/// One kind to deliver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedItem {
    /// The journal row's id, stamped on everything this delivery writes.
    pub delivery_id: String,
    pub kind: String,
    pub key: String,
    /// Where the pod writes this kind and the connector reads it from. Part of
    /// the plan, which a control task wrote, so the connector never takes a
    /// location from the pod.
    pub staging: Staging,
}

/// What the pod staged for one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum StagedState {
    /// The artifact is at the item's staging location.
    Staged {
        rows: i64,
        bytes: i64,
        sha256: String,
    },
    /// It could not be written; the connector sends nothing for this kind.
    Failed { failure: Failure },
}

/// One kind's staging outcome, by the journal row it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedItem {
    pub delivery_id: String,
    #[serde(flatten)]
    pub state: StagedState,
}

/// `stage_delivery`'s output: per kind, what was staged. Measurements and
/// failures only — never a location (see [`PlannedItem::staging`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedReport {
    pub items: Vec<StagedItem>,
}

impl er_dag::PlanDoc for StagedReport {
    const STABLE_NAME: &'static str = "delivery_staged";
}

/// `prepare_delivery`'s output: everything the pod needs and nothing it could
/// use to reach another tenant — the binding and the connection were resolved
/// inside the job's own dataset and org.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryPlan {
    pub binding_id: String,
    pub connection_id: String,
    pub dataset: String,
    pub run_id: String,
    pub snapshot: i64,
    pub config_version: Option<i64>,
    pub format: String,
    pub trigger: Trigger,
    pub destination: S3Destination,
    pub items: Vec<PlannedItem>,
}

impl er_dag::PlanDoc for DeliveryPlan {
    const STABLE_NAME: &'static str = "delivery_plan";
}

/// What happened to one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ItemState {
    /// The object and its manifest are at their keys.
    Sent {
        manifest_key: String,
        rows: i64,
        bytes: i64,
        sha256: String,
        /// A previous attempt had already written the object; this one only
        /// finished what it found.
        already_present: bool,
    },
    Failed {
        failure: Failure,
    },
}

/// One kind's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemOutcome {
    pub delivery_id: String,
    pub kind: String,
    pub key: String,
    #[serde(flatten)]
    pub state: ItemState,
}

/// `push_delivery`'s output.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryReport {
    pub items: Vec<ItemOutcome>,
}

impl er_dag::PlanDoc for DeliveryReport {
    const STABLE_NAME: &'static str = "delivery_report";
}

impl DeliveryReport {
    /// The outcomes that failed.
    pub fn failures(&self) -> impl Iterator<Item = (&ItemOutcome, &Failure)> {
        self.items.iter().filter_map(|i| match &i.state {
            ItemState::Failed { failure } => Some((i, failure)),
            ItemState::Sent { .. } => None,
        })
    }
}

/// `settle_delivery`'s output.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverySettled {
    pub sent: usize,
    pub failed: usize,
}

impl er_dag::PlanDoc for DeliverySettled {
    const STABLE_NAME: &'static str = "delivery_settled";
}

// ---- the manifest -----------------------------------------------------------

/// The manifest written beside every object: enough for a consumer to know
/// what it holds and check it arrived whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub delivery_id: String,
    pub binding_id: String,
    pub dataset: String,
    pub run_id: String,
    pub snapshot: i64,
    pub config_version: Option<i64>,
    pub kind: String,
    pub format: String,
    pub bucket: String,
    pub key: String,
    pub rows: i64,
    pub bytes: i64,
    pub sha256: String,
}

impl Manifest {
    /// The manifest for `item` of `plan`, describing `stamp` — the object as
    /// it IS at the key, which after a crash may have been written by an
    /// earlier attempt of this same delivery.
    #[must_use]
    pub fn new(plan: &DeliveryPlan, item: &PlannedItem, stamp: &Stamp) -> Self {
        Self {
            version: 1,
            delivery_id: item.delivery_id.clone(),
            binding_id: plan.binding_id.clone(),
            dataset: plan.dataset.clone(),
            run_id: plan.run_id.clone(),
            snapshot: plan.snapshot,
            config_version: plan.config_version,
            kind: item.kind.clone(),
            format: plan.format.clone(),
            bucket: plan.destination.bucket.clone(),
            key: item.key.clone(),
            rows: stamp.rows,
            bytes: stamp.bytes,
            sha256: stamp.sha256.clone(),
        }
    }
}

// ---- the transport ----------------------------------------------------------

/// What an object written by a delivery carries about itself, read back from
/// its metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub delivery_id: String,
    pub sha256: String,
    pub rows: i64,
    pub bytes: i64,
}

/// What is at a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// Nothing.
    Free,
    /// An object, with the stamp it carries — `delivery_id` empty when it is
    /// not one a delivery wrote.
    Taken(Stamp),
}

/// A staged artifact, opened for the one read that sends it.
pub type Source = std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>;

/// The largest part held in memory at once. A staged artifact up to this size
/// goes as one PUT; a larger one as a multipart upload of parts this size
/// (S3's floor for every part but the last is 5 MiB). One buffer at a time,
/// whatever the artifact's size (#1848).
pub const PART_BYTES: usize = 8 * 1024 * 1024;

/// The operations a delivery needs from a destination. Every key is a full
/// key within the destination; the protocol, not the transport, decides
/// which keys are written in what order.
pub trait Transport {
    /// What is at `key`.
    fn head(&self, key: &str) -> impl Future<Output = Result<Held, Failure>> + Send;
    /// Stream `body` to `key`, stamped, holding at most one [`PART_BYTES`]
    /// buffer of it at a time.
    fn put_stream(
        &self,
        key: &str,
        body: Source,
        content_type: &str,
        stamp: &Stamp,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    /// Write `body` to `key`, stamped.
    fn put_bytes(
        &self,
        key: &str,
        body: Vec<u8>,
        content_type: &str,
        stamp: &Stamp,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    /// Copy `from` to `to`, stamp included, refusing to replace an object at
    /// `to` where the store can.
    fn copy(&self, from: &str, to: &str) -> impl Future<Output = Result<(), Failure>> + Send;
    /// Remove `key`; absent is not an error.
    fn delete(&self, key: &str) -> impl Future<Output = Result<(), Failure>> + Send;
}

/// One kind's artifact, written and measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub path: PathBuf,
    pub rows: i64,
    pub bytes: i64,
    pub sha256: String,
}

/// A reader that counts and hashes what passes through it, so the protocol
/// knows exactly what it sent — not what the pod said it staged.
struct Measured {
    inner: Source,
    tally: std::sync::Arc<std::sync::Mutex<(Sha256, u64)>>,
}

impl Measured {
    fn wrap(inner: Source) -> (Source, std::sync::Arc<std::sync::Mutex<(Sha256, u64)>>) {
        let tally = std::sync::Arc::new(std::sync::Mutex::new((Sha256::new(), 0_u64)));
        (
            Box::pin(Self {
                inner,
                tally: std::sync::Arc::clone(&tally),
            }),
            tally,
        )
    }
}

impl tokio::io::AsyncRead for Measured {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = self.inner.as_mut().poll_read(cx, buf);
        if let std::task::Poll::Ready(Ok(())) = &polled {
            let read = &buf.filled()[before..];
            if !read.is_empty()
                && let Ok(mut tally) = self.tally.lock()
            {
                tally.0.update(read);
                tally.1 += read.len() as u64;
            }
        }
        polled
    }
}

/// Deliver one staged kind to `key` through `transport`. `staged` is what the
/// pod measured; `open` opens the staged artifact and is called only when the
/// key is free, so a retry that finds its own object never reads it again.
///
/// # Errors
/// A [`Failure`] naming the step: the key held by another delivery is a
/// `conflict`, and it is not touched; bytes that differ from what the pod
/// staged are `internal`, and nothing reaches the key.
pub async fn deliver<T, F, Fut>(
    transport: &T,
    plan: &DeliveryPlan,
    item: &PlannedItem,
    staged: &Stamp,
    open: F,
) -> Result<ItemState, Failure>
where
    T: Transport,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Source, Failure>>,
{
    let format_type = content_type(&plan.format);
    let (stamp, already_present) = match transport.head(&item.key).await? {
        Held::Taken(stamp) if stamp.delivery_id == item.delivery_id => (stamp, true),
        Held::Taken(other) => {
            return Err(Failure::new(
                FailureClass::Conflict,
                format!(
                    "{} already holds {}; it is never overwritten — point the destination's \
                     path template somewhere else",
                    plan.destination.uri(&item.key),
                    if other.delivery_id.is_empty() {
                        "an object this system did not write".to_string()
                    } else {
                        format!("delivery {}", other.delivery_id)
                    }
                ),
            ));
        }
        Held::Free => {
            let stamp = staged.clone();
            let part = part_key(&item.key, &item.delivery_id);
            let sent = async {
                let (body, tally) = Measured::wrap(open().await?);
                transport
                    .put_stream(&part, body, format_type, &stamp)
                    .await?;
                let (sha256, bytes) = {
                    let tally = tally.lock().map_err(|_| {
                        Failure::new(FailureClass::Internal, "the transfer's tally was lost")
                    })?;
                    (hex::encode(tally.0.clone().finalize()), tally.1)
                };
                if i64::try_from(bytes).ok() != Some(stamp.bytes) || sha256 != stamp.sha256 {
                    return Err(Failure::new(
                        FailureClass::Internal,
                        format!(
                            "the staged {} is not what the pod wrote ({bytes} bytes, sha256 \
                             {sha256}; it staged {} bytes, sha256 {}); nothing was copied to \
                             the key",
                            item.kind, stamp.bytes, stamp.sha256
                        ),
                    ));
                }
                transport.copy(&part, &item.key).await
            }
            .await;
            if let Err(failure) = sent {
                let _ = transport.delete(&part).await;
                return Err(failure);
            }
            (stamp, false)
        }
    };
    // The staged copy is litter once the key holds the object — including one
    // a crash between the copy and this delete left behind.
    let part = part_key(&item.key, &item.delivery_id);
    if let Err(e) = transport.delete(&part).await {
        tracing::warn!(er.delivery_id = %item.delivery_id, error_class = e.class.as_str(), "the staged copy could not be removed; the delivery itself is complete");
    }
    let manifest_key = manifest_key(&item.key);
    match transport.head(&manifest_key).await? {
        Held::Taken(m) if m.delivery_id == item.delivery_id => {}
        Held::Taken(_) => {
            return Err(Failure::new(
                FailureClass::Conflict,
                format!(
                    "{} already holds another delivery's manifest; it is never overwritten",
                    plan.destination.uri(&manifest_key)
                ),
            ));
        }
        Held::Free => {
            let manifest = Manifest::new(plan, item, &stamp);
            let body = serde_json::to_vec_pretty(&manifest)
                .map_err(|e| Failure::new(FailureClass::Internal, format!("manifest: {e}")))?;
            transport
                .put_bytes(&manifest_key, body, "application/json", &stamp)
                .await?;
        }
    }
    Ok(ItemState::Sent {
        manifest_key,
        rows: stamp.rows,
        bytes: stamp.bytes,
        sha256: stamp.sha256,
        already_present,
    })
}

/// SHA-256 and size of a file, streamed.
///
/// # Errors
/// The file cannot be read.
pub fn digest(path: &Path) -> std::io::Result<(i64, String)> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut bytes = 0_u64;
    let mut buffer = vec![0_u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        bytes += n as u64;
    }
    Ok((
        i64::try_from(bytes).unwrap_or(i64::MAX),
        hex::encode(hash.finalize()),
    ))
}

// ---- S3 ----------------------------------------------------------------------

/// The S3 metadata keys a delivery stamps (`x-amz-meta-…`).
const META_DELIVERY: &str = "er-delivery-id";
const META_SHA256: &str = "er-sha256";
const META_ROWS: &str = "er-rows";

/// The S3 transport: one bucket, through one client.
pub struct S3Transport {
    client: aws_sdk_s3::Client,
    bucket: String,
    /// Named in every failure, so a refused write says which identity was
    /// refused.
    identity: String,
}

impl S3Transport {
    /// A transport over `client` (the customer's role, assumed) into
    /// `bucket`.
    #[must_use]
    pub fn new(client: aws_sdk_s3::Client, bucket: &str, identity: &str) -> Self {
        Self {
            client,
            bucket: bucket.to_string(),
            identity: identity.to_string(),
        }
    }

    fn fail<E>(&self, what: &str, key: &str, e: &aws_sdk_s3::error::SdkError<E>) -> Failure
    where
        E: aws_sdk_s3::error::ProvideErrorMetadata + std::error::Error + 'static,
    {
        let (class, text) = classify(e);
        Failure::new(
            class,
            crate::connections::failure_detail(
                &format!("{what} s3://{}/{key} as {}", self.bucket, self.identity),
                &text,
            ),
        )
    }

    /// The parts of a multipart upload, `first` (already read, `filled`
    /// bytes) then the rest of `body`, one [`PART_BYTES`] buffer at a time,
    /// then the completion.
    async fn upload_parts(
        &self,
        key: &str,
        upload_id: &str,
        body: &mut Source,
        first: Vec<u8>,
        filled: usize,
    ) -> Result<(), Failure> {
        use aws_sdk_s3::types::{ChecksumAlgorithm, CompletedMultipartUpload, CompletedPart};
        let mut parts = Vec::new();
        let mut buffer = first;
        let mut len = filled;
        let mut number = 1_i32;
        while len > 0 {
            buffer.truncate(len);
            let out = self
                .client
                .upload_part()
                .bucket(&self.bucket)
                .key(key)
                .upload_id(upload_id)
                .part_number(number)
                .checksum_algorithm(ChecksumAlgorithm::Crc32)
                .body(aws_sdk_s3::primitives::ByteStream::from(buffer))
                .send()
                .await
                .map_err(|e| self.fail("could not write", key, &e))?;
            parts.push(
                CompletedPart::builder()
                    .part_number(number)
                    .set_e_tag(out.e_tag().map(str::to_string))
                    .set_checksum_crc32(out.checksum_crc32().map(str::to_string))
                    .build(),
            );
            number += 1;
            buffer = vec![0_u8; PART_BYTES];
            len = fill(body, &mut buffer).await?;
        }
        self.client
            .complete_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .multipart_upload(
                CompletedMultipartUpload::builder()
                    .set_parts(Some(parts))
                    .build(),
            )
            .send()
            .await
            .map(|_| ())
            .map_err(|e| self.fail("could not finish writing", key, &e))
    }

    fn metadata(stamp: &Stamp) -> std::collections::HashMap<String, String> {
        [
            (META_DELIVERY.to_string(), stamp.delivery_id.clone()),
            (META_SHA256.to_string(), stamp.sha256.clone()),
            (META_ROWS.to_string(), stamp.rows.to_string()),
        ]
        .into_iter()
        .collect()
    }
}

/// Classify an S3 call's failure and keep one line of it. A refusal by the
/// destination — a role STS would not let this system assume, a bucket that
/// denies the write or does not exist — is `access`; a timeout, a dispatch
/// failure or a 5xx is `transient`; a failed precondition is `conflict`.
fn classify<E>(e: &aws_sdk_s3::error::SdkError<E>) -> (FailureClass, String)
where
    E: aws_sdk_s3::error::ProvideErrorMetadata + std::error::Error + 'static,
{
    use aws_sdk_s3::error::SdkError;
    let text = aws_sdk_s3::error::DisplayErrorContext(e).to_string();
    let lowered = text.to_ascii_lowercase();
    // Credentials are resolved when the request is signed, so a role that
    // cannot be assumed surfaces from whichever call came first.
    if lowered.contains("credential") || lowered.contains("assumerole") {
        return (FailureClass::Access, text);
    }
    let class = match e {
        SdkError::ServiceError(service) => {
            let status = service.raw().status().as_u16();
            match service.err().code().unwrap_or_default() {
                "AccessDenied"
                | "InvalidAccessKeyId"
                | "SignatureDoesNotMatch"
                | "AllAccessDisabled"
                | "AccountProblem"
                | "InvalidToken"
                | "ExpiredToken"
                | "NoSuchBucket"
                | "PermanentRedirect"
                | "AuthorizationHeaderMalformed" => FailureClass::Access,
                "PreconditionFailed" | "ConditionalRequestConflict" => FailureClass::Conflict,
                "SlowDown" | "InternalError" | "ServiceUnavailable" | "RequestTimeout" => {
                    FailureClass::Transient
                }
                _ => match status {
                    401 | 403 | 404 | 301 => FailureClass::Access,
                    409 | 412 => FailureClass::Conflict,
                    500..=599 | 408 | 429 => FailureClass::Transient,
                    _ => FailureClass::Internal,
                },
            }
        }
        SdkError::TimeoutError(_) | SdkError::DispatchFailure(_) | SdkError::ResponseError(_) => {
            FailureClass::Transient
        }
        _ => FailureClass::Internal,
    };
    (class, text)
}

/// A key as `copy_source` wants it: percent-encoded, `/` kept.
fn encode_key(key: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(key.len());
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Read from `body` until `buffer` is full or the body ends; how many bytes
/// were read. A short count means the body ended.
async fn fill(body: &mut Source, buffer: &mut [u8]) -> Result<usize, Failure> {
    use tokio::io::AsyncReadExt as _;
    let mut filled = 0;
    while filled < buffer.len() {
        let n = body.read(&mut buffer[filled..]).await.map_err(|e| {
            Failure::new(
                FailureClass::Internal,
                format!("reading the staged artifact: {e}"),
            )
        })?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

impl Transport for S3Transport {
    async fn head(&self, key: &str) -> Result<Held, Failure> {
        match self
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
        {
            Ok(object) => {
                let meta = object.metadata();
                let get = |k: &str| meta.and_then(|m| m.get(k)).cloned().unwrap_or_default();
                Ok(Held::Taken(Stamp {
                    delivery_id: get(META_DELIVERY),
                    sha256: get(META_SHA256),
                    rows: get(META_ROWS).parse().unwrap_or_default(),
                    bytes: object.content_length().unwrap_or_default(),
                }))
            }
            Err(e)
                if e.as_service_error().is_some_and(
                    aws_sdk_s3::operation::head_object::HeadObjectError::is_not_found,
                ) =>
            {
                Ok(Held::Free)
            }
            Err(e) => Err(self.fail("could not read", key, &e)),
        }
    }

    async fn put_stream(
        &self,
        key: &str,
        mut body: Source,
        content_type: &str,
        stamp: &Stamp,
    ) -> Result<(), Failure> {
        let mut buffer = vec![0_u8; PART_BYTES];
        let filled = fill(&mut body, &mut buffer).await?;
        if filled < PART_BYTES {
            // Small enough for one request: the common case, and the only one
            // a store without multipart support ever sees.
            buffer.truncate(filled);
            return self
                .client
                .put_object()
                .bucket(&self.bucket)
                .key(key)
                .content_type(content_type)
                .set_metadata(Some(Self::metadata(stamp)))
                .body(aws_sdk_s3::primitives::ByteStream::from(buffer))
                .send()
                .await
                .map(|_| ())
                .map_err(|e| self.fail("could not write", key, &e));
        }
        let upload = self
            .client
            .create_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .content_type(content_type)
            .set_metadata(Some(Self::metadata(stamp)))
            .checksum_algorithm(aws_sdk_s3::types::ChecksumAlgorithm::Crc32)
            .send()
            .await
            .map_err(|e| self.fail("could not start writing", key, &e))?;
        let Some(upload_id) = upload.upload_id().map(str::to_string) else {
            return Err(Failure::new(
                FailureClass::Internal,
                format!(
                    "s3://{}/{key}: the store started an upload with no id",
                    self.bucket
                ),
            ));
        };
        let sent = self
            .upload_parts(key, &upload_id, &mut body, buffer, filled)
            .await;
        if sent.is_err() {
            // An abandoned upload's parts are billed until aborted.
            let _ = self
                .client
                .abort_multipart_upload()
                .bucket(&self.bucket)
                .key(key)
                .upload_id(&upload_id)
                .send()
                .await;
        }
        sent
    }

    async fn put_bytes(
        &self,
        key: &str,
        body: Vec<u8>,
        content_type: &str,
        stamp: &Stamp,
    ) -> Result<(), Failure> {
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .content_type(content_type)
            .set_metadata(Some(Self::metadata(stamp)))
            .if_none_match("*")
            .body(aws_sdk_s3::primitives::ByteStream::from(body))
            .send()
            .await
            .map(|_| ())
            .map_err(|e| self.fail("could not write", key, &e))
    }

    async fn copy(&self, from: &str, to: &str) -> Result<(), Failure> {
        self.client
            .copy_object()
            .bucket(&self.bucket)
            .copy_source(format!("{}/{}", self.bucket, encode_key(from)))
            .key(to)
            .if_none_match("*")
            .send()
            .await
            .map(|_| ())
            .map_err(|e| self.fail("could not copy into", to, &e))
    }

    async fn delete(&self, key: &str) -> Result<(), Failure> {
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map(|_| ())
            .map_err(|e| self.fail("could not remove", key, &e))
    }
}

// ---- artifacts ---------------------------------------------------------------

/// Write `kind` of the run at `snapshot` in `format` to `path`, and measure
/// it. Golden records, duplicate groups and lineage are the export writer's;
/// entity events are the run's own ledger rows ([`write_entity_events`]).
///
/// # Errors
/// A [`Failure`]: `precondition` for a kind and format the writer does not
/// produce, the row ceiling or an expired snapshot; `internal` otherwise.
/// Nothing is left at `path` on error.
#[allow(clippy::too_many_arguments)] // the run's coordinates, each needed
pub fn write_artifact(
    session: &dedupe_core::session::Session,
    entity_type: er_config::EntityType,
    kind: &str,
    format: &str,
    snapshot: i64,
    run_id: &str,
    path: &Path,
    page: i64,
    max_rows: usize,
) -> Result<Artifact, Failure> {
    let path = path.to_path_buf();
    let rows = if kind == "entity_events" {
        write_entity_events(session, snapshot, run_id, format, &path, page, max_rows)
    } else {
        let request = crate::exports::ExportRequest::from_params(&json!({
            "kind": kind,
            "format": format,
            "snapshot": snapshot,
        }))
        .map_err(|m| Failure::new(FailureClass::Precondition, m))?;
        crate::exports::write(session, entity_type, &request, &path, page, max_rows).map(|r| r.rows)
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(message) => {
            let _ = std::fs::remove_file(&path);
            let lowered = message.to_ascii_lowercase();
            let class = if lowered.contains("row ceiling")
                || lowered.contains("snapshot")
                || lowered.contains("jsonl or parquet")
            {
                FailureClass::Precondition
            } else {
                FailureClass::Internal
            };
            return Err(Failure::new(class, format!("writing {kind}: {message}")));
        }
    };
    let (bytes, sha256) = digest(&path).map_err(|e| {
        let _ = std::fs::remove_file(&path);
        Failure::new(FailureClass::Internal, format!("measuring {kind}: {e}"))
    })?;
    Ok(Artifact {
        path,
        rows: i64::try_from(rows).unwrap_or(i64::MAX),
        bytes,
        sha256,
    })
}

/// Write `kind` to its staging location (the pod's half, #1848), and measure
/// it. A file location is written beside itself as `.partial` and renamed
/// into place, so the connector never opens half an artifact; an S3 location
/// is written to the pod's temp directory first and PUT once, tagged for the
/// lake's expiry rule, with the pod's own tenant identity.
///
/// # Errors
/// As [`write_artifact`]; a staging location that cannot be written is
/// `internal`.
#[allow(clippy::too_many_arguments)] // the run's coordinates, each needed
pub fn stage_artifact(
    session: &dedupe_core::session::Session,
    entity_type: er_config::EntityType,
    item: &PlannedItem,
    format: &str,
    snapshot: i64,
    run_id: &str,
    page: i64,
    max_rows: usize,
) -> Result<Artifact, Failure> {
    let internal = |what: &str, e: &dyn std::fmt::Display| {
        Failure::new(
            FailureClass::Internal,
            format!("staging {}: {what}: {e}", item.kind),
        )
    };
    match &item.staging {
        Staging::File { path } => {
            let path = PathBuf::from(path);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| internal("the exports directory", &e))?;
            }
            let partial = PathBuf::from(format!("{}.partial", path.display()));
            let written = write_artifact(
                session,
                entity_type,
                &item.kind,
                format,
                snapshot,
                run_id,
                &partial,
                page,
                max_rows,
            )?;
            std::fs::rename(&partial, &path).map_err(|e| {
                let _ = std::fs::remove_file(&partial);
                internal("moving it into place", &e)
            })?;
            Ok(Artifact { path, ..written })
        }
        Staging::S3 { bucket, key } => {
            let local =
                std::env::temp_dir().join(format!("er-deliver-{}.{format}", item.delivery_id));
            let written = write_artifact(
                session,
                entity_type,
                &item.kind,
                format,
                snapshot,
                run_id,
                &local,
                page,
                max_rows,
            )?;
            let put = crate::exports::s3::put_blocking(bucket, key, &local, content_type(format));
            let _ = std::fs::remove_file(&local);
            put.map_err(|e| internal("the upload", &e))?;
            Ok(Artifact {
                path: PathBuf::from(key),
                ..written
            })
        }
    }
}

/// Open a staged artifact for the one read that sends it (the connector's
/// half). A file through the dispatcher's EFS mount; an object with the
/// connector's own identity, whose role may read `*/exports/delivery-*` and
/// nothing else in the lake bucket.
///
/// # Errors
/// `internal`: the artifact is gone (the pod's write did not land, or the
/// expiry rule reached it first) or could not be read.
pub async fn open_staged(staging: &Staging) -> Result<Source, Failure> {
    let missing = |e: &dyn std::fmt::Display| {
        Failure::new(
            FailureClass::Internal,
            format!(
                "the staged artifact {} could not be opened: {e}",
                staging.describe()
            ),
        )
    };
    match staging {
        Staging::File { path } => {
            let file = tokio::fs::File::open(path).await.map_err(|e| missing(&e))?;
            Ok(Box::pin(file))
        }
        Staging::S3 { bucket, key } => {
            let https = aws_smithy_http_client::Builder::new()
                .tls_provider(aws_smithy_http_client::tls::Provider::Rustls(
                    aws_smithy_http_client::tls::rustls_provider::CryptoMode::Ring,
                ))
                .build_https();
            let config = aws_config::defaults(aws_config::BehaviorVersion::latest())
                .http_client(https)
                .load()
                .await;
            let object = aws_sdk_s3::Client::new(&config)
                .get_object()
                .bucket(bucket)
                .key(key)
                .send()
                .await
                .map_err(|e| missing(&aws_sdk_s3::error::DisplayErrorContext(&e)))?;
            Ok(Box::pin(object.body.into_async_read()))
        }
    }
}

/// Remove a staged artifact once the connector is done with it. A file only:
/// the connector's role cannot delete in the lake bucket, so a staged object
/// is left to the lifecycle rule that expires every export artifact, and a
/// file the connector could not remove is swept with the exports beside it.
pub async fn discard_staged(staging: &Staging) {
    if let Staging::File { path } = staging
        && let Err(e) = tokio::fs::remove_file(path).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, "a staged delivery artifact could not be removed; the exports sweep will");
    }
}

/// The entity-event columns, in order, for every format.
const EVENT_COLUMNS: [&str; 7] = [
    "id",
    "seq",
    "run_id",
    "entity_id",
    "event_type",
    "details",
    "occurred_at",
];

/// A run's entity events — created, merged, split, retired, members added and
/// removed — at `snapshot`, oldest first, to `path`: the run-scoped half of
/// the results that golden records cannot carry, because a golden record says
/// what an entity IS and not what happened to it.
///
/// `details` is a JSON object in JSON Lines and a JSON string in a CSV or
/// Parquet column; `occurred_at` is RFC 3339 text in CSV and JSON Lines and a
/// UTC timestamp in Parquet.
///
/// # Errors
/// A lake read failure, the ceiling, or an I/O failure. Nothing is left at
/// `path` on error.
pub fn write_entity_events(
    session: &dedupe_core::session::Session,
    snapshot: i64,
    run_id: &str,
    format: &str,
    path: &Path,
    page: i64,
    max_rows: usize,
) -> Result<usize, String> {
    let result = write_events_to(session, snapshot, run_id, format, path, page, max_rows);
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

/// Walk every page of the run's events at `snapshot`, oldest first.
fn event_pages(
    session: &dedupe_core::session::Session,
    snapshot: i64,
    run_id: &str,
    page: i64,
    max_rows: usize,
    mut each: impl FnMut(&[er_entities::entity_event::read::ByRunRow]) -> Result<(), String>,
) -> Result<usize, String> {
    let mut rows = 0_usize;
    let mut after: Option<i64> = None;
    loop {
        let page_rows = match er_entities::entity_event::read::by_run(
            session.connection(),
            snapshot,
            run_id,
            None,
            after,
            page,
        ) {
            Ok(found) => found,
            // A lake no run has finished in: nothing yet, not a failure.
            Err(e) if after.is_none() && crate::exports::not_yet_written(&e.to_string()) => {
                return Ok(0);
            }
            Err(e) => return Err(e.to_string()),
        };
        rows += page_rows.len();
        if rows > max_rows {
            return Err(format!(
                "the delivery exceeds the {max_rows}-row ceiling; narrow it, or ask for a higher bound"
            ));
        }
        each(&page_rows)?;
        match (
            i64::try_from(page_rows.len()).ok() == Some(page),
            page_rows.last(),
        ) {
            (true, Some(last)) => after = Some(last.seq),
            _ => return Ok(rows),
        }
    }
}

/// The Parquet schema of the entity-event delivery.
fn event_schema() -> arrow::datatypes::SchemaRef {
    use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
    std::sync::Arc::new(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("seq", DataType::Int64, false),
        Field::new("run_id", DataType::Utf8, false),
        Field::new("entity_id", DataType::Utf8, false),
        Field::new("event_type", DataType::Utf8, false),
        Field::new("details", DataType::Utf8, true),
        Field::new(
            "occurred_at",
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
            false,
        ),
    ]))
}

fn event_batch(
    schema: &arrow::datatypes::SchemaRef,
    rows: &[er_entities::entity_event::read::ByRunRow],
) -> Result<arrow::record_batch::RecordBatch, String> {
    use arrow::array::{ArrayRef, Int64Array, StringArray, TimestampMicrosecondArray};
    use std::sync::Arc;
    let text = |get: fn(&er_entities::entity_event::read::ByRunRow) -> &str| -> ArrayRef {
        Arc::new(StringArray::from_iter_values(rows.iter().map(get)))
    };
    arrow::record_batch::RecordBatch::try_new(
        schema.clone(),
        vec![
            text(|r| r.id.as_str()),
            Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.seq))),
            text(|r| r.run_id.as_str()),
            text(|r| r.entity_id.as_str()),
            text(|r| r.event_type.as_str()),
            Arc::new(StringArray::from(
                rows.iter()
                    .map(|r| r.details.as_ref().map(Value::to_string))
                    .collect::<Vec<_>>(),
            )),
            Arc::new(
                TimestampMicrosecondArray::from_iter_values(
                    rows.iter().map(|r| r.occurred_at.timestamp_micros()),
                )
                .with_timezone("UTC"),
            ),
        ],
    )
    .map_err(|e| format!("events parquet: {e}"))
}

fn write_events_to(
    session: &dedupe_core::session::Session,
    snapshot: i64,
    run_id: &str,
    format: &str,
    path: &Path,
    page: i64,
    max_rows: usize,
) -> Result<usize, String> {
    let file = std::fs::File::create(path).map_err(|e| format!("events file: {e}"))?;
    let mut out = std::io::BufWriter::new(file);
    let write = |e: std::io::Error| format!("events write: {e}");
    let rows = match format {
        "parquet" => {
            let schema = event_schema();
            let mut writer = crate::exports::parquet_writer(&mut out, schema.clone())?;
            let rows = event_pages(session, snapshot, run_id, page, max_rows, |rows| {
                if rows.is_empty() {
                    return Ok(());
                }
                writer
                    .write(&event_batch(&schema, rows)?)
                    .map_err(|e| format!("events parquet: {e}"))
            })?;
            writer.close().map_err(|e| format!("events parquet: {e}"))?;
            rows
        }
        "csv" => {
            out.write_all(format!("{}\n", EVENT_COLUMNS.join(",")).as_bytes())
                .map_err(write)?;
            event_pages(session, snapshot, run_id, page, max_rows, |rows| {
                for r in rows {
                    let details = r.details.as_ref().map(Value::to_string).unwrap_or_default();
                    let line = [
                        r.id.as_str(),
                        &r.seq.to_string(),
                        r.run_id.as_str(),
                        r.entity_id.as_str(),
                        r.event_type.as_str(),
                        &details,
                        &r.occurred_at.to_rfc3339(),
                    ]
                    .map(crate::exports::csv_field)
                    .join(",");
                    out.write_all(line.as_bytes())
                        .and_then(|()| out.write_all(b"\n"))
                        .map_err(write)?;
                }
                Ok(())
            })?
        }
        _ => event_pages(session, snapshot, run_id, page, max_rows, |rows| {
            for r in rows {
                serde_json::to_writer(
                    &mut out,
                    &json!({
                        "id": r.id,
                        "seq": r.seq,
                        "run_id": r.run_id,
                        "entity_id": r.entity_id,
                        "event_type": r.event_type,
                        "details": r.details,
                        "occurred_at": r.occurred_at.to_rfc3339(),
                    }),
                )
                .map_err(|e| format!("events jsonl: {e}"))?;
                out.write_all(b"\n").map_err(write)?;
            }
            Ok(())
        })?,
    };
    out.flush().map_err(write)?;
    Ok(rows)
}

// ---- triggers ----------------------------------------------------------------

/// After a run settles, queue one delivery per `after_run` destination of its
/// dataset (#1607).
///
/// Idempotent per (binding, run): the key is `deliver:<binding>:<run>`, so a
/// settle seen twice queues each delivery once. Best-effort — the run has
/// already succeeded, and a delivery that could not be queued is logged, not
/// propagated into the run.
pub async fn enqueue_after_run(client: &tokio_postgres::Client, settled: &er_entities::job::Job) {
    if settled.state != "succeeded" || !RUN_KINDS.contains(&settled.kind.as_str()) {
        return;
    }
    let Some(dataset_id) = settled.dataset_id.as_deref() else {
        return;
    };
    let bindings = match er_entities::dataset_binding::read::list_for_dataset(client, dataset_id)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(er.job_id = %settled.id, error = %e, "the deliveries after this run were not considered");
            return;
        }
    };
    for binding in bindings.iter().filter(|b| {
        b.direction == "egress" && b.delivery_trigger.as_deref() == Some(crate::bindings::AFTER_RUN)
    }) {
        let params = DeliverParams {
            binding_id: binding.id.clone(),
            run_id: Some(settled.id.clone()),
            trigger: Trigger::AfterRun,
        };
        let idem = format!("deliver:{}:{}", binding.id, settled.id);
        if let Err(e) = crate::pg::enqueue(
            client,
            &settled.org_id,
            Some(dataset_id),
            KIND,
            0,
            Some(&idem),
            Some(&params.to_value()),
            crate::pg::Provenance::actor(ACTOR),
        )
        .await
        {
            tracing::warn!(er.job_id = %settled.id, er.binding_id = %binding.id, error = %e, "a delivery after this run was not queued");
        }
    }
}

/// The schedule params a cron destination's owned `deliver` schedule carries.
#[must_use]
pub fn schedule_params(binding_id: &str) -> Value {
    DeliverParams {
        binding_id: binding_id.to_string(),
        run_id: None,
        trigger: Trigger::Schedule,
    }
    .to_value()
}

/// The webhook payload for a settled delivery: what went where, and where to
/// read the journal. Paths are relative to the API origin.
#[must_use]
pub fn event_data(org: &str, plan: &DeliveryPlan, report: &DeliveryReport, job_id: &str) -> Value {
    let deliveries: Vec<Value> = report
        .items
        .iter()
        .filter_map(|i| match &i.state {
            ItemState::Sent {
                manifest_key,
                rows,
                bytes,
                sha256,
                ..
            } => Some(json!({
                "kind": i.kind,
                "location": plan.destination.uri(&i.key),
                "manifest": plan.destination.uri(manifest_key),
                "rows": rows,
                "bytes": bytes,
                "sha256": sha256,
            })),
            ItemState::Failed { .. } => None,
        })
        .collect();
    let failures: Vec<Value> = report
        .failures()
        .map(|(i, f)| {
            json!({
                "kind": i.kind,
                "location": plan.destination.uri(&i.key),
                "error_class": f.class.as_str(),
                "error_detail": f.detail,
            })
        })
        .collect();
    let mut data = json!({
        "job_id": job_id,
        "binding_id": plan.binding_id,
        "dataset": plan.dataset,
        "run_id": plan.run_id,
        "snapshot": plan.snapshot,
        "format": plan.format,
        "destination": plan.destination.uri(&plan.destination.prefix),
        "deliveries": deliveries,
        "links": {
            "deliveries": format!(
                "/v1/orgs/{org}/datasets/{}/bindings/{}/deliveries",
                plan.dataset, plan.binding_id
            ),
        },
    });
    if !failures.is_empty() {
        data["failures"] = Value::Array(failures);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    fn vars<'a>(kind: &'a str, format: &'a str) -> KeyVars<'a> {
        KeyVars {
            dataset: "contacts",
            kind,
            run_id: "0193a000-0000-7000-8000-000000000001",
            snapshot: 42,
            date: "2026-12-05",
            format,
        }
    }

    #[test]
    fn a_template_renders_every_placeholder_and_stays_relative() {
        assert_eq!(
            render_template(
                crate::bindings::DEFAULT_PATH_TEMPLATE,
                &vars("golden", "csv")
            )
            .unwrap(),
            "contacts/0193a000-0000-7000-8000-000000000001/golden.csv"
        );
        assert_eq!(
            render_template(
                "{date}/{snapshot}/{run_id}-{kind}.{format}",
                &vars("lineage", "parquet")
            )
            .unwrap(),
            "2026-12-05/42/0193a000-0000-7000-8000-000000000001-lineage.parquet"
        );
        let mut escaping = vars("golden", "csv");
        escaping.dataset = "..";
        assert!(render_template("{dataset}/{run_id}", &escaping).is_err());
        escaping.dataset = "a/../b";
        assert!(render_template("{dataset}/{run_id}", &escaping).is_err());
        assert!(render_template("{nope}/{run_id}", &vars("golden", "csv")).is_err());
    }

    #[test]
    fn keys_join_the_prefix_once() {
        assert_eq!(object_key("", "a/b.csv"), "a/b.csv");
        assert_eq!(object_key("out", "a/b.csv"), "out/a/b.csv");
        assert_eq!(object_key("out/", "a/b.csv"), "out/a/b.csv");
        assert_eq!(part_key("out/a.csv", "d1"), "out/a.csv.part-d1");
        assert_eq!(manifest_key("out/a.csv"), "out/a.csv.manifest.json");
        assert_eq!(encode_key("a b/c+d.csv"), "a%20b/c%2Bd.csv");
    }

    #[test]
    fn params_round_trip_and_refuse_strangers() {
        let p = DeliverParams {
            binding_id: "b1".into(),
            run_id: Some("r1".into()),
            trigger: Trigger::AfterRun,
        };
        assert_eq!(DeliverParams::from_params(&p.to_value()).unwrap(), p);
        assert_eq!(
            schedule_params("b2"),
            json!({ "binding_id": "b2", "trigger": "schedule" })
        );
        assert!(DeliverParams::from_params(&json!({ "binding_id": "b", "trigger": "x" })).is_err());
        assert!(
            DeliverParams::from_params(
                &json!({ "binding_id": "b", "trigger": "manual", "bucket": "elsewhere" })
            )
            .is_err(),
            "a job cannot carry its own destination"
        );
    }

    /// An in-memory destination that records every call, and can be told to
    /// fail one.
    #[derive(Default)]
    struct Memory {
        objects: Mutex<BTreeMap<String, (Vec<u8>, Stamp)>>,
        calls: Mutex<Vec<String>>,
        fail_copy: Mutex<bool>,
    }

    impl Memory {
        fn keys(&self) -> Vec<String> {
            self.objects.lock().unwrap().keys().cloned().collect()
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Transport for Memory {
        fn head(&self, key: &str) -> impl Future<Output = Result<Held, Failure>> + Send {
            self.calls.lock().unwrap().push(format!("head {key}"));
            std::future::ready(Ok(self
                .objects
                .lock()
                .unwrap()
                .get(key)
                .map_or(Held::Free, |(_, s)| Held::Taken(s.clone()))))
        }
        fn put_stream(
            &self,
            key: &str,
            mut body: Source,
            _content_type: &str,
            stamp: &Stamp,
        ) -> impl Future<Output = Result<(), Failure>> + Send {
            use tokio::io::AsyncReadExt as _;
            self.calls.lock().unwrap().push(format!("put {key}"));
            let key = key.to_string();
            let stamp = stamp.clone();
            async move {
                let mut bytes = Vec::new();
                body.read_to_end(&mut bytes).await.unwrap();
                self.objects.lock().unwrap().insert(key, (bytes, stamp));
                Ok(())
            }
        }
        fn put_bytes(
            &self,
            key: &str,
            body: Vec<u8>,
            _content_type: &str,
            stamp: &Stamp,
        ) -> impl Future<Output = Result<(), Failure>> + Send {
            self.calls.lock().unwrap().push(format!("put {key}"));
            self.objects
                .lock()
                .unwrap()
                .insert(key.to_string(), (body, stamp.clone()));
            std::future::ready(Ok(()))
        }
        fn copy(&self, from: &str, to: &str) -> impl Future<Output = Result<(), Failure>> + Send {
            self.calls.lock().unwrap().push(format!("copy {to}"));
            if *self.fail_copy.lock().unwrap() {
                return std::future::ready(Err(Failure::new(FailureClass::Transient, "copy: 503")));
            }
            let mut objects = self.objects.lock().unwrap();
            assert!(
                !objects.contains_key(to),
                "the protocol never copies over a key"
            );
            let object = objects.get(from).cloned().unwrap();
            objects.insert(to.to_string(), object);
            std::future::ready(Ok(()))
        }
        fn delete(&self, key: &str) -> impl Future<Output = Result<(), Failure>> + Send {
            self.calls.lock().unwrap().push(format!("delete {key}"));
            self.objects.lock().unwrap().remove(key);
            std::future::ready(Ok(()))
        }
    }

    fn plan() -> DeliveryPlan {
        DeliveryPlan {
            binding_id: "b1".into(),
            connection_id: "c1".into(),
            dataset: "contacts".into(),
            run_id: "r1".into(),
            snapshot: 7,
            config_version: Some(3),
            format: "jsonl".into(),
            trigger: Trigger::AfterRun,
            destination: S3Destination {
                bucket: "acme-results".into(),
                prefix: "er/".into(),
                region: "us-east-1".into(),
                role_arn: "arn:aws:iam::123456789012:role/er-delivery".into(),
                external_id: "er-x".into(),
            },
            items: vec![PlannedItem {
                delivery_id: "d1".into(),
                kind: "golden".into(),
                key: "er/contacts/r1/golden.jsonl".into(),
                staging: Staging::File {
                    path: "/efs/acme/contacts/lake/exports/delivery-d1.jsonl".into(),
                },
            }],
        }
    }

    /// What the pod measured for `body`, staged as delivery d1 with two rows.
    fn staged(body: &str) -> Stamp {
        Stamp {
            delivery_id: "d1".into(),
            sha256: hex::encode(Sha256::digest(body.as_bytes())),
            rows: 2,
            bytes: i64::try_from(body.len()).unwrap(),
        }
    }

    /// An opener over `body`, as the connector opens a staged artifact.
    fn open(body: &str) -> impl FnOnce() -> std::future::Ready<Result<Source, Failure>> {
        let body = body.as_bytes().to_vec();
        move || std::future::ready(Ok(Box::pin(std::io::Cursor::new(body)) as Source))
    }

    fn run<F: Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    #[test]
    fn a_delivery_stages_copies_cleans_up_and_writes_its_manifest_last() {
        let store = Memory::default();
        let plan = plan();
        let item = &plan.items[0];
        let body = "{\"a\":1}\n{\"a\":2}\n";
        let sent = run(deliver(&store, &plan, item, &staged(body), open(body))).unwrap();
        let ItemState::Sent {
            manifest_key,
            rows,
            sha256,
            already_present,
            ..
        } = &sent
        else {
            panic!("{sent:?}")
        };
        assert!(!already_present);
        assert_eq!(*rows, 2);
        assert_eq!(
            store.keys(),
            vec![item.key.clone(), manifest_key.clone()],
            "the object and its manifest, and no staged copy left behind"
        );
        assert_eq!(
            store.calls(),
            vec![
                format!("head {}", item.key),
                format!("put {}.part-d1", item.key),
                format!("copy {}", item.key),
                format!("delete {}.part-d1", item.key),
                format!("head {}.manifest.json", item.key),
                format!("put {}.manifest.json", item.key),
            ]
        );
        let objects = store.objects.lock().unwrap();
        let manifest: Manifest = serde_json::from_slice(&objects[manifest_key].0).unwrap();
        assert_eq!(manifest.sha256, *sha256);
        assert_eq!(manifest.run_id, "r1");
        assert_eq!(manifest.snapshot, 7);
        assert_eq!(manifest.config_version, Some(3));
        assert_eq!(
            objects[&item.key].1.delivery_id, "d1",
            "the object is stamped"
        );
    }

    #[test]
    fn a_retry_after_a_crash_finishes_without_writing_the_object_twice() {
        // The first attempt died after its copy: the object is at the key and
        // the staged copy is still there, with no manifest.
        let store = Memory::default();
        let plan = plan();
        let item = &plan.items[0];
        let stamp = Stamp {
            delivery_id: "d1".into(),
            sha256: "abc".into(),
            rows: 9,
            bytes: 12,
        };
        for key in [item.key.clone(), part_key(&item.key, "d1")] {
            store
                .objects
                .lock()
                .unwrap()
                .insert(key, (b"earlier".to_vec(), stamp.clone()));
        }
        let mut opened = false;
        let sent = run(deliver(&store, &plan, item, &staged("again"), || {
            opened = true;
            std::future::ready(Err(Failure::new(
                FailureClass::Internal,
                "must not be called",
            )))
        }))
        .unwrap();
        assert!(
            !opened,
            "a retry that finds its own object never reads the staged artifact again"
        );
        assert_eq!(
            sent,
            ItemState::Sent {
                manifest_key: manifest_key(&item.key),
                rows: 9,
                bytes: 12,
                sha256: "abc".into(),
                already_present: true,
            },
            "the manifest describes the object that is there"
        );
        assert_eq!(
            store.keys(),
            vec![item.key.clone(), manifest_key(&item.key)]
        );
        assert!(
            !store.calls().iter().any(|c| c.starts_with("copy")),
            "{:?}",
            store.calls()
        );
        // And a third attempt changes nothing at all.
        let before = store.objects.lock().unwrap().clone();
        run(deliver(&store, &plan, item, &staged("x"), open("x"))).unwrap();
        let after = store.objects.lock().unwrap().clone();
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn another_deliverys_object_is_a_conflict_and_is_left_alone() {
        let store = Memory::default();
        let plan = plan();
        let item = &plan.items[0];
        let theirs = Stamp {
            delivery_id: "someone-else".into(),
            sha256: "f".into(),
            rows: 1,
            bytes: 1,
        };
        store
            .objects
            .lock()
            .unwrap()
            .insert(item.key.clone(), (b"theirs".to_vec(), theirs.clone()));
        let err = run(deliver(&store, &plan, item, &staged("ours"), open("ours"))).unwrap_err();
        assert_eq!(err.class, FailureClass::Conflict);
        assert!(err.detail.contains("someone-else"), "{err:?}");
        let objects = store.objects.lock().unwrap();
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[&item.key].0, b"theirs");
        // An object nobody stamped is refused the same way.
        drop(objects);
        store.objects.lock().unwrap().insert(
            item.key.clone(),
            (
                b"hand-made".to_vec(),
                Stamp {
                    delivery_id: String::new(),
                    sha256: String::new(),
                    rows: 0,
                    bytes: 9,
                },
            ),
        );
        let err = run(deliver(&store, &plan, item, &staged("ours"), open("ours"))).unwrap_err();
        assert!(err.detail.contains("did not write"), "{err:?}");
    }

    #[test]
    fn a_failed_copy_leaves_the_key_free_for_the_retry() {
        let store = Memory::default();
        *store.fail_copy.lock().unwrap() = true;
        let plan = plan();
        let item = &plan.items[0];
        let err = run(deliver(&store, &plan, item, &staged("a"), open("a"))).unwrap_err();
        assert_eq!(err.class, FailureClass::Transient);
        assert!(
            !store.keys().contains(&item.key),
            "the key never holds a partial delivery"
        );
        *store.fail_copy.lock().unwrap() = false;
        let sent = run(deliver(&store, &plan, item, &staged("a"), open("a"))).unwrap();
        assert!(matches!(
            sent,
            ItemState::Sent {
                already_present: false,
                ..
            }
        ));
        assert_eq!(
            store.keys(),
            vec![item.key.clone(), manifest_key(&item.key)],
            "the retry's write replaced the stale staged copy and removed it"
        );
    }

    /// #1848: the connector checks what it sent against what the pod
    /// staged. A staged artifact changed in between — truncated, replaced —
    /// never reaches the key, and the staged part is removed.
    #[test]
    fn bytes_that_are_not_what_the_pod_staged_never_reach_the_key() {
        let store = Memory::default();
        let plan = plan();
        let item = &plan.items[0];
        let err = run(deliver(
            &store,
            &plan,
            item,
            &staged("the run's rows"),
            open("tampered"),
        ))
        .unwrap_err();
        assert_eq!(err.class, FailureClass::Internal);
        assert!(err.detail.contains("is not what the pod wrote"), "{err:?}");
        assert!(store.keys().is_empty(), "{:?}", store.keys());
        assert!(!store.calls().iter().any(|c| c.starts_with("copy")));
    }

    /// The S3 transport's write reads the staged artifact a part at a time:
    /// `fill` stops at the buffer, so one PUT is never handed more than
    /// [`PART_BYTES`], and a short read means the artifact ended.
    #[test]
    fn a_staged_artifact_is_read_one_bounded_part_at_a_time() {
        let total = PART_BYTES * 2 + 17;
        let mut body: Source = Box::pin(std::io::Cursor::new(vec![7_u8; total]));
        let mut buffer = vec![0_u8; PART_BYTES];
        let mut reads = Vec::new();
        loop {
            let n = run(fill(&mut body, &mut buffer)).unwrap();
            reads.push(n);
            if n < PART_BYTES {
                break;
            }
        }
        assert_eq!(reads, vec![PART_BYTES, PART_BYTES, 17]);
    }

    /// The connector reads a staged file whole, through the protocol's
    /// measured stream, and discards it afterwards; a missing one is an
    /// `internal` failure naming where it was looked for, and discarding it
    /// twice is not an error.
    #[test]
    fn the_connector_reads_a_staged_file_then_discards_it() {
        let dir = std::env::temp_dir().join(format!("er-staged-{}", er_ids::new_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("delivery-d1.jsonl");
        std::fs::write(&path, "{\"a\":1}\n{\"a\":2}\n").unwrap();
        let staging = Staging::File {
            path: path.to_string_lossy().into_owned(),
        };
        let store = Memory::default();
        let plan = DeliveryPlan {
            items: vec![PlannedItem {
                staging: staging.clone(),
                ..plan().items[0].clone()
            }],
            ..plan()
        };
        let body = "{\"a\":1}\n{\"a\":2}\n";
        let sent = run(async {
            let sent = deliver(&store, &plan, &plan.items[0], &staged(body), || {
                open_staged(&staging)
            })
            .await;
            discard_staged(&staging).await;
            discard_staged(&staging).await;
            sent
        })
        .unwrap();
        assert!(matches!(sent, ItemState::Sent { .. }), "{sent:?}");
        assert_eq!(
            store.objects.lock().unwrap()[&plan.items[0].key].0,
            body.as_bytes()
        );
        assert!(!path.exists(), "discarded once sent");
        let Err(missing) = run(open_staged(&staging)) else {
            panic!("a missing staged file must not open");
        };
        assert_eq!(missing.class, FailureClass::Internal);
        assert!(missing.detail.contains("delivery-d1.jsonl"), "{missing:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The staging location is the export location under the tenant's own
    /// area, named for the delivery, so the connector's role can be granted
    /// `*/exports/delivery-*` and nothing else in the lake bucket.
    #[test]
    fn a_kind_is_staged_beside_the_lake_or_under_the_tenant_prefix() {
        let file = Staging::for_delivery(
            &json!({ "ER_LAKE_DATA_PATH": "/efs/acme/contacts/lake/data" }),
            "0193a000-0000-7000-8000-000000000001",
            "csv",
            None,
        )
        .unwrap();
        assert_eq!(
            file,
            Staging::File {
                path: "/efs/acme/contacts/lake/exports/delivery-0193a000-0000-7000-8000-000000000001.csv"
                    .into()
            }
        );
        let s3 = Staging::for_delivery(
            &json!({ "ER_LAKE_DATA_PATH": "s3://lake/_isolation/probe-a/lake/" }),
            "0193a000-0000-7000-8000-000000000001",
            "parquet",
            Some("_isolation/probe-a/"),
        )
        .unwrap();
        assert_eq!(
            s3,
            Staging::S3 {
                bucket: "lake".into(),
                key: "_isolation/probe-a/exports/delivery-0193a000-0000-7000-8000-000000000001.parquet"
                    .into()
            }
        );
        // An S3 lake with no enrolled prefix has nowhere of its own to stage.
        assert!(
            Staging::for_delivery(
                &json!({ "ER_LAKE_DATA_PATH": "s3://lake/x/lake/" }),
                "d1",
                "csv",
                None
            )
            .is_err()
        );
        assert!(Staging::for_delivery(&json!({}), "d1", "xml", None).is_err());
        // The plan carries it across the pod boundary.
        let back: PlannedItem =
            serde_json::from_value(serde_json::to_value(&plan().items[0]).unwrap()).unwrap();
        assert_eq!(back, plan().items[0]);
    }

    #[test]
    fn the_report_and_the_event_name_what_failed_and_where() {
        let plan = plan();
        let report = DeliveryReport {
            items: vec![
                ItemOutcome {
                    delivery_id: "d1".into(),
                    kind: "golden".into(),
                    key: "er/contacts/r1/golden.jsonl".into(),
                    state: ItemState::Sent {
                        manifest_key: "er/contacts/r1/golden.jsonl.manifest.json".into(),
                        rows: 4,
                        bytes: 10,
                        sha256: "ab".into(),
                        already_present: false,
                    },
                },
                ItemOutcome {
                    delivery_id: "d2".into(),
                    kind: "lineage".into(),
                    key: "er/contacts/r1/lineage.jsonl".into(),
                    state: ItemState::Failed {
                        failure: Failure::new(FailureClass::Access, "AccessDenied\nsecond line"),
                    },
                },
            ],
        };
        // The report crosses the pod boundary as JSON.
        let back: DeliveryReport =
            serde_json::from_value(serde_json::to_value(&report).unwrap()).unwrap();
        assert_eq!(back, report);
        let data = event_data("acme", &plan, &report, "j1");
        assert_eq!(
            data["deliveries"][0]["location"],
            "s3://acme-results/er/contacts/r1/golden.jsonl"
        );
        assert_eq!(data["failures"][0]["error_class"], "access");
        assert_eq!(
            data["failures"][0]["error_detail"], "AccessDenied",
            "one line"
        );
        assert_eq!(
            data["links"]["deliveries"],
            "/v1/orgs/acme/datasets/contacts/bindings/b1/deliveries"
        );
        assert_eq!(data["destination"], "s3://acme-results/er/");
    }
}
