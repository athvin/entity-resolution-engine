//! The job-dispatcher loop, shared by the standalone `er-dispatcher` binary and
//! `er-server`'s in-process mode (the merged `web-api` service). It polls the
//! Postgres SKIP-LOCKED queue; for each claimed job it opens the org's DuckLake
//! and runs the matching `er-cli` op IN-PROCESS (no per-run k8s Jobs), marks the
//! outcome, and emits the `job.<state>` webhook. Idle passes back off; a
//! Postgres failure is returned (fatal to the caller); `term` requests a drain
//! of the in-flight job then a clean exit.
//!
//! INPUT RESOLUTION (from the org row + env): the lake from `ER_LAKE_CATALOG` +
//! `ER_LAKE_DATA_PATH`; the config from `ER_CONFIG_PATH`; deliveries from
//! `<drop_root>/<source>.csv` per configured source; the model from
//! `ER_MODEL_PATH` + `ER_TF_PATH` (+ `ER_MODEL_VERSION` / `ER_TF_SNAPSHOT_ID`),
//! with an optional `ER_LEXICON_PATH`. A job whose required inputs are absent is
//! FAILED with a clear reason, never silently skipped.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::{Job, pg, webhook};

const IDLE_MIN: Duration = Duration::from_millis(500);
const IDLE_MAX: Duration = Duration::from_secs(5);

/// How often the scheduler tick runs. Cron's resolution is one minute and the
/// tick is idempotent per minute, so this only has to be comfortably under a
/// minute — it is not the firing precision.
const SCHEDULE_TICK_EVERY: Duration = Duration::from_secs(20);

/// How many webhook deliveries one loop pass may attempt.
///
/// Bounded so a backlog cannot starve job dispatch — whatever is left is still
/// due next pass. Small because each attempt is a network round trip with a
/// 10s ceiling; a bigger budget would let one unreachable subscriber stall the
/// loop for minutes.
const DELIVERY_BUDGET: usize = 8;

/// How often unresolved remote attempts are reconciled (#1133). Well inside
/// the delivery grace, so a settled attempt is released within one interval.
const REMOTE_RECONCILE_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// How often the S3 auto-ingest poller sweeps (E9c).
///
/// Slower than the scheduler tick on purpose. The sweep costs one listing per
/// configured source per tenant with auto-ingest on, which is a billed S3
/// request, and the thing it is waiting for — a human or a nightly export
/// dropping a file — does not happen on a twenty-second cadence. A minute of
/// latency on an import nobody is watching is free; the requests are not.
const S3_POLL_EVERY: Duration = Duration::from_secs(60);

/// How often the retention sweep runs. Hourly rather than daily so a restart
/// never postpones it a full day (each tick's deadline starts at boot), and
/// because an in-window sweep is one indexed probe per table — cheap enough
/// that cadence is not worth tuning.
const RETENTION_SWEEP_EVERY: Duration = Duration::from_secs(3600);

/// Poll + run jobs until `term` is set or a Postgres failure occurs. Returns
/// `Ok(())` on a clean (term-requested) exit; `Err` on a control-plane failure
/// (the caller decides whether that's fatal — the standalone binary exits
/// non-zero so k8s restarts it; the in-process spawn logs and lets the API keep
/// serving).
///
/// # Errors
/// Propagates a Postgres claim/mark/lookup failure.
pub async fn run_loop(
    client: &mut tokio_postgres::Client,
    http: &reqwest::Client,
    term: &AtomicBool,
    mut executor: Option<crate::executor::Executor>,
    mut watch_frames: Option<tokio::sync::mpsc::UnboundedReceiver<er_k8s::WatchFrame>>,
) -> Result<(), tokio_postgres::Error> {
    if let Some(ex) = executor.as_mut() {
        ex.adopt().await;
    }
    tracing::info!("the dispatcher is up");
    let mut idle = IDLE_MIN;
    let mut next_schedule_tick = tokio::time::Instant::now();
    let mut next_s3_poll = tokio::time::Instant::now();
    let mut next_retention_sweep = tokio::time::Instant::now();
    let mut next_ops_snapshot = tokio::time::Instant::now();
    let mut next_remote_reconcile = tokio::time::Instant::now();
    // Read once: the paths are operator-owned deployment configuration, and
    // the registry they name is reloaded on every evidence read.
    let remote_recovery =
        crate::remote_attempts::Recovery::from_lookup(|name| std::env::var(name).ok());
    if let Some(Err(e)) = &remote_recovery {
        tracing::error!(error = %e, "DuckFleet recovery is misconfigured; held attempts stay held");
    }
    // Built lazily: see the poll tick below.
    while !term.load(Ordering::SeqCst) {
        if tokio::time::Instant::now() >= next_ops_snapshot {
            next_ops_snapshot = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
            if let Err(e) = crate::ops::snapshot(client).await {
                tracing::warn!(error = %e, "the operational queue snapshot failed");
            }
            if let Some(ex) = executor.as_ref()
                && let Err(e) = ex.operational_snapshot().await
            {
                tracing::warn!(error = %crate::errfmt::chain(&e), "the operational pod snapshot failed");
            }
        }
        // Schedules fire from here. Cheap (one query when nothing is due) and
        // rate-limited, so it rides the job loop rather than owning a task: one
        // loop means one place that stops on SIGTERM.
        if tokio::time::Instant::now() >= next_schedule_tick {
            next_schedule_tick = tokio::time::Instant::now() + SCHEDULE_TICK_EVERY;
            if let Err(error) = crate::source_activation::recover_projections(client).await {
                tracing::warn!(
                    sqlstate = error.code().map(tokio_postgres::error::SqlState::code),
                    "source activation configuration refreshes will retry"
                );
            }
            match schedule_tick(client, chrono::Utc::now()).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(count = n, "the scheduler enqueued jobs"),
                // A tick failure must not take the job loop down with it: the
                // queue keeps draining and the next tick retries.
                Err(e) => tracing::warn!(error = %e, "a scheduler tick failed"),
            }
        }
        // Auto-ingest (E9c) rides the loop for the reason the scheduler tick
        // does: one loop means one thing to stop on SIGTERM. A client is
        // built per connection only when one of its bindings is due, so a
        // deployment with no S3 source binding never constructs an AWS
        // client and never resolves a credential.
        if tokio::time::Instant::now() >= next_s3_poll {
            next_s3_poll = tokio::time::Instant::now() + S3_POLL_EVERY;
            match s3_poll_tick(client).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(count = n, "s3 auto-ingest landed objects"),
                // Same rule as the scheduler tick and the webhook drain: a
                // failure here must not take the job loop down, or one
                // tenant's misconfigured bucket stops every tenant's jobs.
                Err(e) => tracing::warn!(error = %e, "an s3 auto-ingest tick failed"),
            }
        }

        // Retention (spec 5.24): retire audit and settled webhook-delivery
        // rows past the deployment window. Hourly and batched — cheap when
        // nothing is old enough, convergent over a backlog — and it rides the
        // loop for the same one-thing-to-stop-on-SIGTERM reason the others do.
        if tokio::time::Instant::now() >= next_retention_sweep {
            next_retention_sweep = tokio::time::Instant::now() + RETENTION_SWEEP_EVERY;
            match pg::purge_expired(client).await {
                Ok((0, 0)) => {}
                Ok((audit, deliveries)) => tracing::info!(
                    audit,
                    deliveries,
                    "the retention sweep retired expired rows"
                ),
                // The same rule as every tick: a failure must not take the
                // job loop down; the next sweep retries.
                Err(e) => tracing::warn!(error = %e, "a retention sweep failed"),
            }
        }

        // Remote-attempt reconciliation (#1133): settle fences whose owner can
        // no longer submit, from durable evidence only. Cheap when nothing is
        // held (one indexed probe); a failure holds, it never releases.
        if tokio::time::Instant::now() >= next_remote_reconcile {
            next_remote_reconcile = tokio::time::Instant::now() + REMOTE_RECONCILE_EVERY;
            match crate::remote_attempts::sweep(client, remote_recovery.as_ref()).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(count = n, "remote attempts were reconciled"),
                Err(e) => tracing::warn!(error = %e, "a remote attempt reconciliation failed"),
            }
        }

        // Deliver what the emit sites recorded. The outbox is drained here
        // rather than at emit time so a subscriber that is briefly unreachable
        // gets the event late instead of never — before this, every emit site
        // POSTed inline and dropped the outcome with `let _ =`.
        let drained = match webhook::drain(client, http, DELIVERY_BUDGET).await {
            Ok(n) => n,
            // A delivery failure is recorded, not propagated; a Postgres
            // failure here must not take the job loop down either, for the
            // same reason the scheduler tick does not.
            Err(e) => {
                tracing::warn!(error = %e, "the webhook drain failed");
                0
            }
        };

        // The executor's machinery (§5.1): watch transitions as they arrived,
        // then the passes — cancel sweep, readiness, launcher, the two sweeps.
        let mut executor_worked = false;
        if let Some(ex) = executor.as_mut() {
            if let Some(frames) = watch_frames.as_mut() {
                while let Ok(frame) = frames.try_recv() {
                    ex.apply_frame(frame).await;
                    executor_worked = true;
                }
            }
            executor_worked |= ex.passes().await;
        }

        if dispatch_once(client, executor.as_mut()).await? || drained > 0 || executor_worked {
            idle = IDLE_MIN; // did work; poll again immediately
        } else {
            tokio::time::sleep(idle).await; // empty queue; back off (SIGTERM
            idle = (idle * 2).min(IDLE_MAX); // is seen at the next loop top)
        }
    }
    tracing::info!("the dispatcher is draining and will exit");
    Ok(())
}

/// The actor every auto-ingested delivery is attributed to.
///
/// Named for the mechanism rather than borrowed from a person or an operator
/// key, the same way W0.2 stamps `created_by = 'scheduler'`: nobody authorised
/// this particular import, and attributing it to whoever last configured the
/// bucket would make the audit log read as though they had.
const S3_ACTOR: &str = "s3-ingest";

/// Sweep every S3 source binding that is due (#1606), landing at most one
/// object per binding. Returns how many landed.
///
/// What is read comes from the bound connection — bucket, prefix and the role
/// assumed with its external id — and the cadence from the binding:
/// `continuous` polls every tick, a cron once in each minute it matches. An
/// operator's org-level S3 columns are first converged onto a generated
/// connection and bindings ([`converge_operator_s3`]), so they ride the same
/// path rather than a second one.
///
/// # The order of the last two steps is the whole correctness argument
///
/// The delivery is published and *then* the cursor advances. The other order
/// is tempting — it would make a re-ingest impossible — and it is wrong: a
/// cursor advanced before a download that then fails would skip that object
/// permanently, and the tenant's file would be silently never read. This order
/// can at worst land the same bytes twice, which shows up as a duplicate run
/// in the job list and is recoverable. One failure mode is visible and
/// survivable; the other is silent data loss.
///
/// # A wrong role fails the connection's health, not a run
///
/// A listing refused by S3 or STS is recorded as the connection's last test
/// outcome and the binding is stepped over; no delivery, so no run, so nothing
/// to fail. The next tick (or matching minute) tries again.
///
/// # Errors
/// Propagates a Postgres read failure. Per-binding problems are logged and
/// stepped over — one tenant's misconfigured bucket must not stop another
/// tenant's imports.
pub async fn s3_poll_tick(client: &tokio_postgres::Client) -> Result<usize, tokio_postgres::Error> {
    converge_operator_s3(client).await?;
    let bindings = er_entities::dataset_binding::read::s3_sources(client).await?;
    if bindings.is_empty() {
        return Ok(0);
    }
    let now = chrono::Utc::now();
    let mut watchers: std::collections::HashMap<String, crate::s3_ingest::Watcher> =
        std::collections::HashMap::new();
    let mut landed = 0usize;
    for binding in bindings {
        let Some(source) = binding.source.clone() else {
            continue;
        };
        let cadence = binding
            .cadence
            .as_deref()
            .unwrap_or(crate::bindings::CONTINUOUS);
        if !crate::bindings::due(cadence, binding.last_polled_at, now) {
            continue;
        }
        if let Err(e) =
            er_entities::dataset_binding::update::mark_polled(client, &binding.binding_id).await
        {
            tracing::warn!(er.binding_id = %binding.binding_id, error = %e, "s3 ingress could not stamp the poll");
            continue;
        }
        let settings = match crate::connections::s3_settings_stored(&binding.settings) {
            Ok(s) => s,
            Err(why) => {
                tracing::warn!(er.binding_id = %binding.binding_id, reason = %why, "s3 ingress skipped a binding whose connection settings no longer validate");
                continue;
            }
        };
        let listing_prefix =
            crate::bindings::s3_listing_prefix(&settings.prefix, binding.read_spec.as_ref());
        // An id a caller chose, or one another connection holds, is never
        // used to assume a role (#1767). The refusal is the connection's
        // health, like a refused listing, and the binding is stepped over.
        if let Some(refusal) = crate::pg::assume_refusal(client, &settings).await? {
            tracing::warn!(er.binding_id = %binding.binding_id, "s3 ingress refused to assume the connection's role; recorded on the connection");
            let _ = er_entities::connection::update::record_check(
                client,
                false,
                &refusal,
                &binding.org_id,
                &binding.connection_id,
            )
            .await;
            continue;
        }
        let watcher = match watchers.entry(binding.connection_id.clone()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                match crate::connections::s3_client(&settings, "er-s3-ingress").await {
                    Ok(s3) => e.insert(crate::s3_ingest::Watcher::with_client(s3)),
                    Err(refusal) => {
                        tracing::warn!(er.binding_id = %binding.binding_id, reason = %refusal, "s3 ingress refused to build a client");
                        continue;
                    }
                }
            }
        };
        if poll_binding(
            client,
            watcher,
            &binding,
            &settings,
            &listing_prefix,
            &source,
        )
        .await?
        {
            landed += 1;
        }
    }
    Ok(landed)
}

/// One due binding: list, compare with the cursor, land, advance. `Ok(true)`
/// when an object landed.
async fn poll_binding(
    client: &tokio_postgres::Client,
    watcher: &crate::s3_ingest::Watcher,
    binding: &er_entities::dataset_binding::read::S3SourcesRow,
    settings: &crate::connections::S3Settings,
    listing_prefix: &str,
    source: &str,
) -> Result<bool, tokio_postgres::Error> {
    let mut skipped = Vec::new();
    let newest = watcher
        .newest(&settings.bucket, listing_prefix, source, &mut skipped)
        .await;
    for why in &skipped {
        tracing::info!(er.binding_id = %binding.binding_id, er.source = %source, reason = ?why, "s3 ingress passed over an object");
    }
    let (drop, etag) = match newest {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(false),
        Err(e) => {
            // A refused listing is the connection's health, not a run's
            // failure: recorded where `GET …/connections/{id}` shows it.
            let detail = format!(
                "s3 ingress could not list s3://{}/{listing_prefix}/{source}/: {}",
                settings.bucket,
                crate::errfmt::chain(&e)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(300)
                    .collect::<String>()
            );
            tracing::warn!(er.binding_id = %binding.binding_id, er.source = %source, "s3 ingress could not list the source; recorded on the connection");
            let _ = er_entities::connection::update::record_check(
                client,
                false,
                &detail,
                &binding.org_id,
                &binding.connection_id,
            )
            .await;
            return Ok(false);
        }
    };
    let cursors = er_entities::s3_ingest_cursor::read::by_org(client, &binding.dataset_id).await?;
    let seen = cursors
        .iter()
        .find(|c| c.source == source)
        .map(|c| (c.object_key.as_str(), c.etag.as_deref()));
    if !crate::s3_ingest::is_new(&drop, etag.as_deref(), seen) {
        return Ok(false);
    }
    let Some(org) = pg::get_org_by_id(client, &binding.org_id).await? else {
        return Ok(false);
    };
    let Some(dataset) = pg::get_dataset_by_id(client, &binding.dataset_id).await? else {
        return Ok(false);
    };
    // The same gate both hand-driven delivery paths go through, so an
    // auto-ingest cannot land on a suspended tenant the API would have
    // refused. Its reason is logged because this line is its only reader.
    let (org_row, delivery_dataset, delivery_config, drop_root) =
        match crate::delivery_preconditions(client, &org.name, &dataset.name, source).await {
            Ok(t) => t,
            Err(refusal) => {
                tracing::warn!(
                    er.org = %org.name,
                    er.source = %source,
                    er.object_key = %drop.key,
                    reason = %refusal.reason(),
                    "s3 ingress did not land an object"
                );
                return Ok(false);
            }
        };
    // An org already at its limit takes nothing more: say so without paying
    // for the download, every poll, until the allowance moves (#1687).
    if let Some(detail) = crate::at_limit_detail(client, &org_row).await {
        tracing::warn!(er.org = %org.name, er.source = %source, er.object_key = %drop.key, reason = %detail, "s3 ingress did not land an object: the record allowance is used");
        return Ok(false);
    }
    let delivery_id = er_ids::new_v7();
    let Some(part) = crate::s3_ingest::staging_path(Path::new(&drop_root), source, &delivery_id)
    else {
        tracing::warn!(er.org = %org.name, er.source = %source, "s3 ingress refused the source: it would not stay inside the drop root");
        return Ok(false);
    };
    let bytes = match watcher.download(&settings.bucket, &drop.key, &part).await {
        Ok(n) => n,
        Err(e) => {
            // A `.part` left behind would accumulate every tick.
            let _ = tokio::fs::remove_file(&part).await;
            tracing::warn!(er.org = %org.name, er.source = %source, error = %crate::errfmt::chain(&e), "s3 ingress failed to download");
            return Ok(false);
        }
    };
    let landing = land_s3_object(
        client,
        &S3Object {
            org: &org_row,
            dataset: &delivery_dataset,
            spec: &delivery_config.sources[source],
            drop_root: &drop_root,
            source,
            delivery_id: &delivery_id,
            part: &part,
            bytes,
        },
    )
    .await;
    if landing != S3Landing::Landed {
        // Leaving the cursor alone is the retry: the next poll finds the
        // object new, and lands it once whatever stopped it has cleared.
        tracing::warn!(
            er.org = %org.name,
            er.source = %source,
            er.object_key = %drop.key,
            outcome = ?landing,
            "s3 ingress did not land an object; the cursor stays put so the next poll retries"
        );
        return Ok(false);
    }
    if let Err(e) = er_entities::s3_ingest_cursor::create::advance(
        client,
        &er_ids::new_v7(),
        &org.id,
        Some(binding.dataset_id.as_str()),
        source,
        &drop.key,
        etag.as_deref(),
        drop.size,
        &delivery_id,
        Some(binding.binding_id.as_str()),
    )
    .await
    {
        // Published but not remembered: the next poll lands it again. Loud,
        // because a cursor that never advances is an ingest loop.
        tracing::warn!(er.org = %org.name, er.source = %source, error = %e, "s3 ingress landed but its cursor did not advance, so it will be re-ingested");
        return Ok(false);
    }
    Ok(true)
}

/// One S3 object downloaded to its staging path, ready to land.
pub struct S3Object<'a> {
    pub org: &'a pg::OrgDetail,
    pub dataset: &'a pg::DatasetDetail,
    pub spec: &'a er_config::SourceSpec,
    pub drop_root: &'a str,
    pub source: &'a str,
    pub delivery_id: &'a str,
    /// The staged bytes, at `s3_ingest::staging_path(drop_root, source, delivery_id)`.
    pub part: &'a Path,
    pub bytes: u64,
}

/// What became of one downloaded S3 object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum S3Landing {
    /// Published, and its run queued.
    Landed,
    /// Refused by the org's record allowance (#1687), with the reason: the
    /// staged bytes are removed and nothing is queued.
    Refused(String),
    /// Publication or the enqueue refused it, with this status — commonly a
    /// run already in flight.
    NotPublished(u16),
}

/// Land one downloaded S3 object: the org's record allowance first (#1687) —
/// the check every delivery path shares, so an object that would take the org
/// past its limit, counting what is still in flight, lands nothing — then the
/// same publication an upload gets. The caller advances the cursor only on
/// [`S3Landing::Landed`]; a refused object stays new to the poller, so it
/// lands by itself once the allowance allows it.
pub async fn land_s3_object(client: &tokio_postgres::Client, object: &S3Object<'_>) -> S3Landing {
    if let Some(detail) = crate::allowance_verdict(
        client,
        object.org,
        object.dataset,
        object.source,
        &object.spec.record_id_column,
        object.part,
    )
    .await
    {
        let _ = tokio::fs::remove_file(object.part).await;
        return S3Landing::Refused(detail);
    }
    let response = crate::finish_delivery(
        client,
        S3_ACTOR,
        // A poll is not a request: the run roots its own trace.
        None,
        &crate::StagedDelivery {
            org: &object.org.name,
            org_id: &object.org.id,
            source: object.source,
            delivery_id: object.delivery_id,
            dataset_id: &object.dataset.id,
            config_version: object
                .dataset
                .active_config_version
                .filter(|_| crate::source_activation::pin_writes_enabled()),
            drop_root: object.drop_root,
            spec: object.spec,
            bytes: object.bytes,
            action: "import.s3",
            client_key: None,
        },
    )
    .await;
    if response.status().is_success() {
        S3Landing::Landed
    } else {
        S3Landing::NotPublished(response.status().as_u16())
    }
}

/// The name a generated operator connection takes.
const OPERATOR_CONNECTION: &str = "s3-ingest";

/// Move every org whose operator S3 columns are set onto a generated
/// connection and source bindings (#1606), idempotently, every tick.
///
/// The columns remain the operator's input — `POST /v1/orgs` and the BYO
/// dataset path still write them — so this converges rather than migrates
/// once: the generated connection (this system's own identity, which is what
/// the columns always meant) follows the columns' bucket and prefix, and each
/// mapped source of the default dataset's active config gets a `continuous`
/// binding unless it already has one. The cursor carries over untouched: it is
/// keyed by dataset and source, exactly what the binding feeds.
///
/// # Errors
/// Propagates a Postgres failure.
pub async fn converge_operator_s3(
    client: &tokio_postgres::Client,
) -> Result<usize, tokio_postgres::Error> {
    let orgs = er_entities::org::read::with_s3_ingest(client).await?;
    let mut created = 0usize;
    for org in orgs {
        let Some(bucket) = org.s3_ingest_bucket.clone() else {
            continue;
        };
        let prefix = org.s3_ingest_prefix.clone().unwrap_or_default();
        let Some(dataset_id) = pg::default_dataset_id(client, &org.id).await? else {
            continue;
        };
        let settings = serde_json::json!({
            "bucket": bucket,
            "prefix": prefix,
            "region": std::env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".to_string()),
            "identity": "host",
        });
        let existing = pg::list_connections(client, &org.id).await?;
        let connection_id = if let Some(c) = existing.iter().find(|c| {
            c.provider == "s3" && c.settings.get("identity").and_then(Value::as_str) == Some("host")
        }) {
            if c.settings.get("bucket") != settings.get("bucket")
                || c.settings.get("prefix") != settings.get("prefix")
            {
                er_entities::connection::update::patch(
                    client,
                    c.display_name.as_deref(),
                    &c.directions,
                    &settings,
                    &org.id,
                    &c.id,
                )
                .await?;
            }
            c.id.clone()
        } else {
            let mut name = OPERATOR_CONNECTION.to_string();
            let mut n = 1;
            while existing.iter().any(|c| c.name == name) {
                n += 1;
                name = format!("{OPERATOR_CONNECTION}-{n}");
            }
            if crate::connections::s3_settings_stored(&settings).is_err() {
                tracing::warn!(er.org = %org.name, "the operator's S3 ingest columns do not name a valid bucket; not converged");
                continue;
            }
            pg::create_connection(
                client,
                &org.id,
                &name,
                Some("S3 ingest (operator)"),
                crate::connections::Provider::S3,
                &serde_json::json!(["ingress"]),
                &settings,
            )
            .await?
        };
        let detail = pg::OrgDetail::from(org);
        let Ok(config) = crate::org_active_config(client, &detail).await else {
            continue;
        };
        let bound =
            er_entities::dataset_binding::read::list_for_dataset(client, &dataset_id).await?;
        for (source, spec) in &config.sources {
            if spec.columns.is_empty()
                || bound.iter().any(|b| {
                    b.direction == "ingress" && b.source.as_deref() == Some(source.as_str())
                })
            {
                continue;
            }
            match er_entities::dataset_binding::create::create(
                client,
                &er_ids::new_v7(),
                &detail.id,
                &dataset_id,
                &connection_id,
                "ingress",
                Some(source.as_str()),
                Some(&serde_json::json!({ "key_pattern": crate::bindings::DEFAULT_KEY_PATTERN })),
                Some(crate::bindings::CONTINUOUS),
                None,
                None,
                None,
                None,
                None,
            )
            .await
            {
                Ok(_) => created += 1,
                // A binding a concurrent dispatcher just wrote.
                Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(created)
}

/// Enqueue a job for every enabled schedule whose cron matches `now`'s minute.
/// Returns how many were enqueued.
///
/// Before this existed, `schedules` was inert storage: the table, its CRUD and
/// its cron validation all shipped, but nothing ever read a row to enqueue
/// anything and `last_enqueued_at` was never written. Every schedule in the
/// product — including `config.correction_pass.cadence` — simply never fired.
///
/// Two properties worth stating, because both are deliberate:
///
/// **Exactly once per minute, even with several dispatchers.** The firing is
/// keyed `sched:<schedule_id>:<yyyymmddhhmm>` and `pg::enqueue` upserts on the
/// idempotency key, so two replicas ticking the same minute produce one job and
/// both see it. `last_enqueued_at` is written for operators to read; it is not
/// what makes the firing unique.
///
/// **No catch-up.** A dispatcher down across a firing does not backfill it on
/// return, exactly like cron(8). Backfilling would convert an outage into a
/// burst of identical runs, which for a `run_all_full` is the most expensive
/// thing this system can do.
///
/// # Errors
/// Propagates a Postgres read/enqueue failure.
pub async fn schedule_tick(
    client: &tokio_postgres::Client,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<usize, tokio_postgres::Error> {
    let minute_key = now.format("%Y%m%d%H%M").to_string();
    let mut enqueued = 0usize;
    for schedule in pg::due_schedules(client).await? {
        // A row whose cron cannot be parsed is reported, not silently skipped —
        // the API rejects these on the way in, so one here is a data-level
        // surprise worth seeing.
        let Ok(expr) = crate::cron::Cron::parse(&schedule.cron) else {
            tracing::warn!(
                er.schedule_id = %schedule.id,
                cron = ?schedule.cron,
                "the schedule has an unrunnable cron; skipping it"
            );
            continue;
        };
        if !expr.matches_at(now) {
            continue;
        }
        let key = format!("sched:{}:{minute_key}", schedule.id);
        let (_job, inserted) = pg::enqueue_scheduled(
            client,
            &schedule.org_id,
            Some(&schedule.dataset_id),
            &schedule.kind,
            &key,
            Some(&schedule.params),
            &schedule.id,
            // A cron tick has no caller to inherit from, so the run roots its
            // own trace. The tick gets a span of its own once the subscriber
            // exists, and this becomes that span's context.
            None,
        )
        .await?;
        // A replayed firing (same minute, another tick or another replica) comes
        // back as the existing row and must not be counted or re-stamped.
        if inserted {
            pg::mark_schedule_enqueued(client, &schedule.id).await?;
            enqueued += 1;
        }
    }
    Ok(enqueued)
}

/// A tenant's active registry model, resolved before the blocking half runs.
/// Claim one job and PLAN it. `Ok(true)` claimed and planned one, `Ok(false)`
/// there was nothing to claim, `Err` a Postgres failure (fatal to the caller).
///
/// The work itself then rides the executor's passes and watch as one
/// Kubernetes Job per task attempt. This function runs no stage: the dispatcher
/// stopped executing pipeline work when the in-process arm was deleted (#645).
///
/// **Without an executor it claims nothing**, deliberately. A dispatcher with
/// no namespace and no in-cluster identity — which is every host, and so every
/// `make run` — has nothing to execute a job with, and claiming one would mark
/// a row `running` that nothing could ever advance. Returning `Ok(false)` lets
/// the loop idle instead, which is what the Phase 4 decision (#638) chose for
/// local development: `make run` and `scripts/frontend-dev/up.sh` keep
/// API-only work.
///
/// There is no per-kind allowlist to consult, and no second path to fall
/// through to. A kind the DAG registry cannot parse is refused terminally by
/// `plan_claimed` with that reason on the row — a better answer than the arm's
/// generic "dispatcher does not handle job kind", and now the only one.
///
/// Takes no mailer and no provisioning profile: the executor owns both, because
/// it owns the settle that sends the run report and the control task that
/// provisions.
///
/// # Errors
/// Propagates a Postgres claim/plan failure.
pub async fn dispatch_once(
    client: &tokio_postgres::Client,
    executor: Option<&mut crate::executor::Executor>,
) -> Result<bool, tokio_postgres::Error> {
    let Some(ex) = executor else {
        return Ok(false);
    };
    let Some(job) = pg::claim(client, pg::org_job_cap()).await? else {
        return Ok(false);
    };
    if let Some(failure) = er_entities::config_job_order::read::predecessor_failure(client, &job.id)
        .await?
        .into_iter()
        .next()
    {
        crate::taskpg::refuse_plan(
            client,
            &job.id,
            "config",
            &format!("prerequisite job {} did not succeed", failure.id),
        )
        .await?;
        return Ok(true);
    }
    if let Some(elapsed) = job
        .started_at
        .and_then(|at| (at - job.created_at).to_std().ok())
    {
        er_obs::operational::job_dispatched(
            er_obs::operational::Class::from_value(job.resource_class.as_deref()),
            elapsed,
        );
    }
    ex.plan_claimed(&job).await;
    Ok(true)
}

/// How many approved reviews one tick will stage.
///
/// A cap rather than unbounded: a tenant that tags a thousand groups should see
/// them merged over several ticks instead of one job holding the org's single
/// writer slot for an hour. The remainder keeps its tag and is picked up next
/// tick, which is why removing the tag as it is staged matters.
pub(crate) const MAX_APPROVED: i64 = 200;

/// Job kinds a run report is sent for: the ones whose outcome a steward is
/// waiting on.
///
/// `lake_maintain` is deliberately absent — it is platform housekeeping on a
/// schedule, and a tenant cannot act on it, so mailing them would train them to
/// filter the whole thread. `provision` is absent because the tenant-create UI
/// already polls it with a progress indicator. Both still emit webhooks and
/// still appear in the runs list; this is about what is worth an interruption.
const REPORTED_KINDS: [&str; 4] = ["run_all_full", "run_all_incremental", "correct", "train"];

/// The org env key holding the report recipients, comma-separated.
const REPORT_TO_KEY: &str = "ER_RUN_REPORT_TO";

/// The run-report messages to send for a settled job, one per recipient.
///
/// Empty means send nothing, and there are four reasons for that: the tenant has
/// not configured reporting, the kind is not one a steward waits on, the job was
/// requeued rather than settled, or every configured address was blank.
///
/// **Recipients are an explicit address list, not a derived one.** er-server has
/// no user roster — membership lives in the frontend's own database, and
/// inventing a cross-store read for a notification would be a worse trade than
/// asking an operator for addresses. So `ER_RUN_REPORT_TO` sits in the org's
/// `env` beside the nine other `ER_*` keys the dispatcher already reads, and its
/// ABSENCE is the opt-out: a tenant who has not asked for mail does not get any.
///
/// Pure so the whole decision is testable without a mailer, a Postgres or a
/// job: every branch below is a rule someone will want to change later.
pub(crate) fn run_report_messages(
    org_name: &str,
    env: &Value,
    job: &Job,
    entity_counts: &[(String, i64)],
) -> Vec<crate::mail::Message> {
    // A requeued job has not settled; reporting per attempt is how three
    // notifications get sent for one incident. Same rule the webhook follows.
    if job.state == "queued" || !REPORTED_KINDS.contains(&job.kind.as_str()) {
        return Vec::new();
    }
    let Some(to) = env_str(env, REPORT_TO_KEY) else {
        return Vec::new();
    };
    let recipients: Vec<&str> = to
        .split(',')
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .collect();
    if recipients.is_empty() {
        return Vec::new();
    }

    let summary = entity_counts
        .iter()
        .map(|(kind, count)| format!("  {count} {kind}"))
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    let mut params = std::collections::BTreeMap::new();
    params.insert("org".to_string(), json!(org_name));
    params.insert("kind".to_string(), json!(job.kind));
    params.insert("state".to_string(), json!(job.state));
    params.insert("job_id".to_string(), json!(job.id));
    if let Some(run_id) = &job.run_id {
        params.insert("run_id".to_string(), json!(run_id));
    }
    if let Some(detail) = &job.error_detail {
        params.insert("error".to_string(), json!(detail));
    }
    if !summary.is_empty() {
        params.insert("summary".to_string(), json!(summary));
    }

    recipients
        .into_iter()
        .map(|address| crate::mail::Message {
            to: address.to_string(),
            template: "run_report".to_string(),
            params: params.clone(),
            org: Some(org_name.to_string()),
        })
        .collect()
}

/// The `entity.*` webhook event name for one `entity_events.event_type`, or
/// `None` for a ledger kind that is not subscribable.
///
/// Spelled out as literals rather than `format!("entity.{kind}")` for two
/// reasons. The catalog gate reads the emit sites looking for the event string,
/// so a computed name would — correctly — fail it: a name nothing *says* is a
/// name nothing can be shown to emit. And it makes the exclusion explicit.
/// `edge_cut` is in the ledger's kind list but has no writer (the `cut_edges`
/// relation has no producer either), so it stays out of the catalog by the
/// catalog's own rule, rather than being listed and never delivered.
fn entity_event_name(kind: &str) -> Option<&'static str> {
    match kind {
        "created" => Some("entity.created"),
        "member_added" => Some("entity.member_added"),
        "member_removed" => Some("entity.member_removed"),
        "merged" => Some("entity.merged"),
        "split" => Some("entity.split"),
        "retired" => Some("entity.retired"),
        _ => None,
    }
}

/// Record one `entity.<kind>` webhook event per kind the run produced.
///
/// Aggregated per kind on purpose. O3a left entity events out of the catalog
/// precisely because "thousands of un-retried POSTs per run would be worse than
/// none", and the outbox O3b built fixes the retry half without touching the
/// volume: a 10M-row corpus still produces millions of ledger rows. So this is
/// at most six events per run, each carrying its count and where to read the
/// rows — the standard webhook shape of notify rather than deliver, and lossless
/// because the detail stays retrievable.
///
/// Best-effort, like the job event: the run's work is already committed, and a
/// subscriber lookup that fails must not retroactively fail the run. A kind with
/// no catalog entry is LOGGED rather than dropped silently, so a ledger kind
/// that gains a writer surfaces as an operator-visible line instead of as
/// events that quietly never arrive.
pub(crate) async fn emit_entity_aggregates(
    client: &tokio_postgres::Client,
    job: &Job,
    counts: &[(String, i64)],
) {
    let org_name = match pg::get_org_by_id(client, &job.org_id).await {
        Ok(Some(org)) => org.name,
        // Subscribers key on the org's id, so an unresolvable public handle
        // degrades the payload rather than skipping the delivery.
        Ok(None) => job.org_id.clone(),
        Err(e) => {
            tracing::warn!(
                er.job_id = %job.id,
                error = %e,
                "the entity-event aggregate was not recorded: resolving the org failed"
            );
            return;
        }
    };
    // The detail route lives under the job's dataset; a run without one (an
    // org-level job cannot produce entity events, but degrade rather than
    // skip) falls back to the sweep's universal name.
    let ds_name = match job.dataset_id.as_deref() {
        Some(id) => match pg::get_dataset_by_id(client, id).await {
            Ok(Some(d)) => d.name,
            _ => "default".to_string(),
        },
        None => "default".to_string(),
    };
    for (kind, n) in counts {
        let Some(event) = entity_event_name(kind) else {
            tracing::warn!(
                er.job_id = %job.id,
                count = n,
                er.event_kind = ?kind,
                "entity events have no catalog entry, so nothing could have subscribed to them; not delivered"
            );
            continue;
        };
        let data = json!({
            // The run id IS the job id (`run_job` takes `&job.id`), named both
            // ways because a subscriber correlating with `job.*` wants the one
            // and a subscriber fetching the detail wants the other.
            "run_id": job.id,
            "job_id": job.id,
            "event_type": kind,
            "count": n,
            "detail_path": format!(
                "/v1/orgs/{org_name}/datasets/{ds_name}/runs/{}/entity-events?event_type={kind}",
                job.id
            ),
        });
        if let Err(e) = webhook::emit(
            client,
            &job.org_id,
            job.dataset_id.as_deref(),
            &org_name,
            event,
            &data,
        )
        .await
        {
            tracing::warn!(er.job_id = %job.id, er.event = %event, error = %e, "the event was not recorded");
        }
    }
}

/// Seconds since the Unix epoch (the run-stamp wall clock).
pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `secs` since the epoch as `YYYY-MM-DD HH:MM:SS` (UTC) — the lake's timestamp
/// literal form. Howard Hinnant's civil-from-days: exact + dependency-free.
pub(crate) fn fmt_epoch(secs: u64) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

fn env_str<'a>(env: &'a Value, key: &str) -> Option<&'a str> {
    env.get(key).and_then(Value::as_str)
}

/// Append a trained TF snapshot's rows to the frozen-TF CSV the tenant env
/// names (the org's own copy under a seeding profile, #1827), writing the
/// header only when the file is new.
///
/// The file is keyed by `(model_version, tf_snapshot_id, column_name)`, so
/// snapshots coexist and each model reads only its own rows.
pub(crate) fn append_tf_snapshot(tf_path: &str, tf_rows: &str) -> Result<(), String> {
    use std::io::Write;
    let existing = std::fs::metadata(tf_path).is_ok_and(|m| m.len() > 0);
    let mut lines = tf_rows.lines();
    let header = lines.next().unwrap_or_default();
    let body: Vec<&str> = lines.filter(|l| !l.trim().is_empty()).collect();
    if body.is_empty() && existing {
        // A model with no TF columns trains fine and writes only a header;
        // appending nothing is the correct no-op, not a failure.
        return Ok(());
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(tf_path)
        .map_err(|e| format!("open {tf_path} to append the TF snapshot: {e}"))?;
    if !existing {
        writeln!(file, "{header}").map_err(|e| format!("write TF header: {e}"))?;
    }
    for line in body {
        writeln!(file, "{line}").map_err(|e| format!("append TF row: {e}"))?;
    }
    Ok(())
}

/// `CREATE DATABASE <db>` on the maintenance connection, if absent.
///
/// The identifier is built by [`crate::provision::tenant_database`], which folds
/// everything but `[a-z0-9]` to `_`, so it cannot carry a quote — but it is still
/// double-quoted here, because `CREATE DATABASE` takes no parameters and a
/// hand-built identifier is exactly the shape that becomes an injection the day
/// someone relaxes the folding.
pub(crate) async fn create_tenant_database(maint_dsn: &str, database: &str) -> Result<(), String> {
    let client = pg::connect(maint_dsn).await.map_err(|e| {
        format!(
            "connect to the provisioning maintenance DSN: {}",
            crate::errfmt::chain(&e)
        )
    })?;
    let existing = client
        .query("SELECT 1 FROM pg_database WHERE datname = $1", &[&database])
        .await
        .map_err(|e| format!("look up database {database}: {}", crate::errfmt::chain(&e)))?;
    if !existing.is_empty() {
        return Ok(());
    }
    let quoted = database.replace('"', "\"\"");
    client
        .batch_execute(&format!("CREATE DATABASE \"{quoted}\""))
        .await
        .map_err(|e| format!("create database {database}: {}", crate::errfmt::chain(&e)))?;
    Ok(())
}

/// `DROP DATABASE <db> WITH (FORCE)` on the maintenance connection, if
/// present — the org purge's last step (#544). Quoted for the reason
/// [`create_tenant_database`] gives.
///
/// `FORCE` ends the sessions still open on the database, and Postgres lets a
/// caller end only the sessions of a role whose privileges it has. Since #1815
/// those are the tenant's own catalog role, the database's namesake. A
/// superuser has every role's privileges; a `CREATEROLE` maintenance role
/// (`er_provisioner` on Aurora) holds only `ADMIN OPTION` on the roles it
/// created, which Postgres 16+ grants without `INHERIT`, so a single lingering
/// tenant session fails its purge with 42501 (found auditing #1833). The
/// maintenance role therefore takes the tenant role's privileges first —
/// `INHERIT TRUE, SET FALSE`, the least that lets it end those sessions — and
/// that membership goes when [`drop_tenant_role`] drops the role.
pub(crate) async fn drop_tenant_database(maint_dsn: &str, database: &str) -> Result<(), String> {
    let client = pg::connect(maint_dsn).await.map_err(|e| {
        format!(
            "connect to the provisioning maintenance DSN: {}",
            crate::errfmt::chain(&e)
        )
    })?;
    let quoted = database.replace('"', "\"\"");
    // Absent for a tenant that predates #1815 (its catalog used the maintenance
    // login, whose sessions the caller may always end), and on a retry after
    // the role was dropped.
    let lacks_privileges = client
        .query_opt(
            "SELECT 1 FROM pg_roles \
             WHERE rolname = $1 AND NOT pg_has_role(current_user, oid, 'USAGE')",
            &[&database],
        )
        .await
        .map_err(|e| {
            format!(
                "read the privileges on role {database}: {}",
                crate::errfmt::chain(&e)
            )
        })?
        .is_some();
    if lacks_privileges {
        client
            .batch_execute(&format!(
                "GRANT \"{quoted}\" TO CURRENT_USER WITH INHERIT TRUE, SET FALSE"
            ))
            .await
            .map_err(|e| {
                format!(
                    "take the privileges of role {database}: {}",
                    crate::errfmt::chain(&e)
                )
            })?;
    }
    client
        .batch_execute(&format!(
            "DROP DATABASE IF EXISTS \"{quoted}\" WITH (FORCE)"
        ))
        .await
        .map_err(|e| format!("drop database {database}: {}", crate::errfmt::chain(&e)))
}

/// A Postgres-mode tenant's catalog, with its own login (#1815): the role
/// `role` (the database's namesake), its password set to `password`, then the
/// database (via [`create_tenant_database`]), then the grants that confine the
/// role to it.
///
/// - The role: `LOGIN`, and nothing else — no `CREATEDB`, no `CREATEROLE`, not
///   a superuser — so a tenant's task pods, which hold this credential, can
///   neither create a database nor manage a role.
///
///   `NOSUPERUSER` (with `NOREPLICATION` and `NOBYPASSRLS`) is stated at
///   `CREATE ROLE` only. The `ALTER ROLE` that sets the password names `LOGIN
///   NOCREATEDB NOCREATEROLE` and must not name `SUPERUSER` in either form:
///   Postgres refuses an `ALTER ROLE` that mentions the attribute at all, even
///   to deny it, unless the caller is a superuser — and on Aurora nothing is
///   one, `er_provisioner` is `CREATEDB CREATEROLE`. Naming it failed every
///   self-serve provision there with 42501 (#1833). In its place the role's
///   attributes are read back after the `ALTER`, so a pre-existing role that
///   holds any of them is refused rather than handed to task pods.
/// - `REVOKE ALL ON DATABASE … FROM PUBLIC`: every role may `CONNECT` to every
///   database by default, which is how one tenant's credential would reach
///   another's catalog. Then `CONNECT, CREATE, TEMPORARY` to the tenant's role
///   alone (`CREATE` because DuckLake makes a metadata schema per dataset).
/// - `USAGE, CREATE ON SCHEMA public` inside the database, where DuckLake keeps
///   the default dataset's metadata; Postgres 15+ no longer grants `CREATE` on
///   `public` to everyone.
///
/// The maintenance role owns the database, which is what lets it grant on it
/// and later drop it. It needs `CREATEDB` and `CREATEROLE`, and need not be a
/// superuser: every statement here is one such a role may run on Postgres 16+
/// (`pg_provision_nonsuperuser.rs` provisions and purges with one).
///
/// Idempotent, and a retry re-sets the password: the caller records the same
/// password in `tenant_catalog_roles` only after this succeeds, so the role and
/// the row cannot disagree for long.
///
/// The password reaches Postgres in `ALTER ROLE … PASSWORD '…'`, which takes no
/// parameter; it is hex (`provision::new_role_password`), so it needs no
/// quoting, and an error from this statement is reported without its text.
pub(crate) async fn create_tenant_catalog(
    maint_dsn: &str,
    role: &str,
    password: &str,
) -> Result<(), String> {
    if !password.chars().all(|c| c.is_ascii_hexdigit()) || password.is_empty() {
        return Err("a catalog-role password must be non-empty hex".to_string());
    }
    let quoted = role.replace('"', "\"\"");
    let literal = role.replace('\'', "''");
    let client = pg::connect(maint_dsn).await.map_err(|e| {
        format!(
            "connect to the provisioning maintenance DSN: {}",
            crate::errfmt::chain(&e)
        )
    })?;
    client
        .batch_execute(&format!(
            "DO $$ BEGIN \
               IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{literal}') THEN \
                 CREATE ROLE \"{quoted}\" LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE \
                   NOREPLICATION NOBYPASSRLS; \
               END IF; \
             END $$"
        ))
        .await
        .map_err(|e| format!("create role {role}: {}", crate::errfmt::chain(&e)))?;
    client
        .batch_execute(&format!(
            "ALTER ROLE \"{quoted}\" WITH LOGIN NOCREATEDB NOCREATEROLE \
             PASSWORD '{password}'"
        ))
        // Not `{e}` with the statement: it carries the password.
        .await
        .map_err(|e| {
            format!(
                "set the password of role {role}: {}",
                e.code().map_or("?", |c| c.code())
            )
        })?;
    // What the ALTER can no longer state, checked instead (#1833).
    let privileged: bool = client
        .query_one(
            "SELECT rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls \
             FROM pg_roles WHERE rolname = $1",
            &[&role],
        )
        .await
        .map_err(|e| {
            format!(
                "read back the attributes of role {role}: {}",
                crate::errfmt::chain(&e)
            )
        })?
        .get(0);
    if privileged {
        return Err(format!(
            "role {role} already exists with an attribute a tenant's catalog login must not \
             have (SUPERUSER, CREATEDB, CREATEROLE, REPLICATION or BYPASSRLS)"
        ));
    }
    drop(client);
    create_tenant_database(maint_dsn, role).await?;
    let client = pg::connect(maint_dsn).await.map_err(|e| {
        format!(
            "connect to the provisioning maintenance DSN: {}",
            crate::errfmt::chain(&e)
        )
    })?;
    client
        .batch_execute(&format!(
            "REVOKE ALL ON DATABASE \"{quoted}\" FROM PUBLIC; \
             GRANT CONNECT, CREATE, TEMPORARY ON DATABASE \"{quoted}\" TO \"{quoted}\""
        ))
        .await
        .map_err(|e| {
            format!(
                "confine role {role} to its database: {}",
                crate::errfmt::chain(&e)
            )
        })?;
    drop(client);
    let inside = pg::connect(&crate::provision::maintenance_dsn_for(maint_dsn, role))
        .await
        .map_err(|e| {
            format!(
                "connect to the tenant database {role}: {}",
                crate::errfmt::chain(&e)
            )
        })?;
    inside
        .batch_execute(&format!(
            "GRANT USAGE, CREATE ON SCHEMA public TO \"{quoted}\""
        ))
        .await
        .map_err(|e| {
            format!(
                "grant role {role} the public schema: {}",
                crate::errfmt::chain(&e)
            )
        })
}

/// `DROP ROLE IF EXISTS <role>` on the maintenance connection: a purged
/// tenant's catalog login (#1815), after its database is gone. A `CREATEROLE`
/// maintenance role may drop it because Postgres 16+ gave it `ADMIN OPTION` on
/// the role when it created it; the drop also removes the membership
/// [`drop_tenant_database`] took.
pub(crate) async fn drop_tenant_role(maint_dsn: &str, role: &str) -> Result<(), String> {
    let client = pg::connect(maint_dsn).await.map_err(|e| {
        format!(
            "connect to the provisioning maintenance DSN: {}",
            crate::errfmt::chain(&e)
        )
    })?;
    let quoted = role.replace('"', "\"\"");
    client
        .batch_execute(&format!("DROP ROLE IF EXISTS \"{quoted}\""))
        .await
        .map_err(|e| format!("drop role {role}: {}", crate::errfmt::chain(&e)))
}

/// `DROP SCHEMA <schema> CASCADE` in a tenant's catalog database: one
/// dataset's DuckLake metadata (#544). The schema name is built by
/// [`crate::provision::dataset_schema`], folded to `[a-z0-9_]`, and quoted
/// anyway.
pub(crate) async fn drop_catalog_schema(catalog_dsn: &str, schema: &str) -> Result<(), String> {
    // The org env holds the catalog in the form DuckLake attaches
    // (`postgres:` + the DSN, #1796); tokio-postgres takes the DSN alone.
    let dsn = crate::provision::catalog_connection_dsn(catalog_dsn);
    let client = pg::connect(dsn).await.map_err(|e| {
        // The DSN carries the tenant role's password (#1815); a driver error
        // may quote it.
        crate::provision::redact_catalog_password(
            &format!(
                "connect to the tenant catalog: {}",
                crate::errfmt::chain(&e)
            ),
            catalog_dsn,
        )
    })?;
    let quoted = schema.replace('"', "\"\"");
    client
        .batch_execute(&format!("DROP SCHEMA IF EXISTS \"{quoted}\" CASCADE"))
        .await
        .map_err(|e| format!("drop schema {schema}: {}", crate::errfmt::chain(&e)))
}

#[cfg(test)]
mod tests {
    use super::fmt_epoch;

    #[test]
    fn fmt_epoch_matches_known_instants() {
        assert_eq!(fmt_epoch(0), "1970-01-01 00:00:00");
        assert_eq!(fmt_epoch(1_767_323_045), "2026-01-02 03:04:05");
    }
}

#[cfg(test)]
mod run_report_tests {
    use super::{REPORT_TO_KEY, run_report_messages};
    use crate::Job;
    use serde_json::json;

    fn job(kind: &str, state: &str) -> Job {
        let at = "2026-01-02T03:04:05Z".parse().expect("a fixed timestamp");
        Job {
            id: "01JOB000000000000000000001".to_string(),
            org_id: "uuid-acme".to_string(),
            dataset_id: None,
            kind: kind.to_string(),
            params: json!({}),
            state: state.to_string(),
            priority: 0,
            idempotency_key: None,
            run_id: Some("01RUN000000000000000000001".to_string()),
            attempt: 1,
            max_attempts: 3,
            error_class: None,
            error_detail: None,
            not_before: None,
            created_by: None,
            schedule_id: None,
            resource_class: None,
            trace_context: None,
            structural_fingerprint: None,
            policy_hash: None,
            image_digest: None,
            clear_number: None,
            owner_epoch: None,
            created_at: at,
            updated_at: at,
            started_at: None,
            finished_at: None,
        }
    }

    #[test]
    fn a_tenant_that_asked_for_reports_gets_one_per_recipient() {
        let env = json!({ REPORT_TO_KEY: "ops@acme.test, steward@acme.test" });
        let sent = run_report_messages("acme", &env, &job("run_all_full", "succeeded"), &[]);
        assert_eq!(
            sent.iter().map(|m| m.to.as_str()).collect::<Vec<_>>(),
            vec!["ops@acme.test", "steward@acme.test"],
            "addresses are split on commas and trimmed"
        );
        assert!(sent.iter().all(|m| m.template == "run_report"));
        assert_eq!(sent[0].org.as_deref(), Some("acme"));
    }

    #[test]
    fn absence_is_the_opt_out() {
        // The default must be silence. A tenant who never asked for mail must
        // not receive any because a run happened to finish.
        assert!(
            run_report_messages("acme", &json!({}), &job("run_all_full", "succeeded"), &[])
                .is_empty()
        );
        // Configured-but-blank is the same answer, not a message to "".
        for blank in ["", "   ", ",", " , "] {
            let env = json!({ REPORT_TO_KEY: blank });
            assert!(
                run_report_messages("acme", &env, &job("run_all_full", "succeeded"), &[])
                    .is_empty(),
                "blank recipients {blank:?} must send nothing rather than mail an empty address"
            );
        }
    }

    #[test]
    fn a_requeued_job_is_not_an_outcome() {
        // The rule the webhook already follows: a job that fails twice and then
        // succeeds is ONE outcome. Reporting per attempt is how three
        // notifications get sent for one incident.
        let env = json!({ REPORT_TO_KEY: "ops@acme.test" });
        assert!(run_report_messages("acme", &env, &job("run_all_full", "queued"), &[]).is_empty());
    }

    #[test]
    fn housekeeping_kinds_are_not_reported() {
        let env = json!({ REPORT_TO_KEY: "ops@acme.test" });
        for kind in ["lake_maintain", "provision", "apply_corrections"] {
            assert!(
                run_report_messages("acme", &env, &job(kind, "succeeded"), &[]).is_empty(),
                "{kind} is not a kind a steward waits on, and mailing it teaches them to filter \
                 the whole thread"
            );
        }
        for kind in ["run_all_full", "run_all_incremental", "correct", "train"] {
            assert_eq!(
                run_report_messages("acme", &env, &job(kind, "succeeded"), &[]).len(),
                1,
                "{kind} changes a tenant's corpus or produces a model, so it is reported"
            );
        }
    }

    #[test]
    fn a_failure_carries_its_reason_and_a_success_carries_its_counts() {
        let env = json!({ REPORT_TO_KEY: "ops@acme.test" });

        let mut failed = job("correct", "failed");
        failed.error_detail = Some("no model_registry row has status='active'".to_string());
        let sent = run_report_messages("acme", &env, &failed, &[]);
        let rendered = crate::mail::render(&sent[0]).expect("renders");
        assert!(
            rendered.subject.contains("correct failed"),
            "{}",
            rendered.subject
        );
        assert!(
            rendered.body.contains("no model_registry row"),
            "a failure report must say why: {}",
            rendered.body
        );

        let counts = vec![("merged".to_string(), 4_i64), ("created".to_string(), 2)];
        let ok = run_report_messages("acme", &env, &job("run_all_full", "succeeded"), &counts);
        let rendered = crate::mail::render(&ok[0]).expect("renders");
        assert!(
            rendered.body.contains("4 merged") && rendered.body.contains("2 created"),
            "a success report must say what changed: {}",
            rendered.body
        );
        assert!(
            !rendered.body.contains("Why it failed"),
            "a success must not carry a failure section: {}",
            rendered.body
        );
    }
}
