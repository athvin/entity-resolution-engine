//! Outbound webhook delivery (the send side of `webhooks.py`): sign an event
//! payload with the subscriber's HMAC-SHA256 secret and POST it to the
//! registered URL. Registration (CRUD) lives in `lib.rs`/`pg.rs`; this is the
//! delivery. [`emit_job_event`] records the event in the job-settle transaction;
//! the dispatcher's outbox drain performs retries and backoff afterward.

// `KeyInit` is explicit since hmac 0.13 (the digest-0.11 line): `new_from_slice`
// moved out of what `Mac` alone brings into scope.
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::pg;

/// Every event type this system can emit, with what it means.
///
/// This exists because a subscription was previously an unvalidated free-form
/// array: `webhooks_for_delivery` just tests whether the subscriber's `events`
/// list contains the fired type, so a tenant could subscribe to
/// `entity.merged`, or to `job.succeeded` with the typo, and wait forever for a
/// delivery that was never going to arrive. Nothing told them, and nothing
/// could — there was no list of what exists. (`entity.merged` has a producer as
/// of O3c-2; `entity.edge_cut` is the one that still does not, and is refused
/// for exactly the same reason the typo is.)
///
/// Adding an event means adding it here, which is also what makes it
/// subscribable. A type absent from this list is refused at registration
/// instead of accepted and silently never delivered.
pub const EVENT_CATALOG: [(&str, &str); 15] = [
    (
        "job.succeeded",
        "A queued job finished successfully. Fired once per OUTCOME, not per \
         attempt — a job that failed twice and then succeeded delivers one \
         success. A run carries `run_id`, the `snapshot` holding its results \
         and `links` that read exactly that snapshot; an export carries \
         `export_id` and its download link. Missed it? `GET …/runs` serves \
         each run's `snapshot`, so the same results are a poll away.",
    ),
    (
        "job.failed",
        "A job failed terminally, after exhausting retries if its failure was \
         retryable. The payload carries the job's `error_class`, so a subscriber \
         can tell a missing input (precondition) from a real fault.",
    ),
    (
        "job.canceled",
        "An operator canceled the job. Until this release cancel delivered \
         nothing at all, so a system waiting on an outcome waited forever.",
    ),
    (
        "config.published",
        "A config version became the active one. Carries the version, the change \
         TIER and the blocks that moved, so a subscriber can tell a threshold \
         tweak (tier A, which re-reads existing scores) from a comparison \
         change (tier C, which retrains and re-resolves the corpus) without \
         diffing YAML.",
    ),
    (
        "import.received",
        "A delivery landed and its run was queued. Fired when the file is \
         committed to the drop root, not when the run finishes — those are \
         different questions, and `job.succeeded` already answers the second, \
         keyed by the `job_id` this payload carries.",
    ),
    (
        "review.resolved",
        "A steward resolved a review and the decision was APPLIED to the lake. \
         Not fired at the moment of resolution: a resolution is staged and \
         drained later, and a subscriber acting on an intent the engine has not \
         enforced yet would read a corpus that disagrees with the event. \
         Carries the verdict, including a dismissal.",
    ),
    (
        "entity.created",
        "A run created entities that did not exist before. AGGREGATED: one \
         event per kind per run, carrying the count and `detail_path`, not one \
         event per entity — a run over a large corpus writes millions of ledger \
         rows and a POST each would be worse than none.",
    ),
    (
        "entity.member_added",
        "Records joined entities that already existed. Aggregated per run like \
         every `entity.*` event. This is the kind that tells a downstream \
         system a golden record it already holds has changed underneath it, \
         without it having to diff the whole corpus.",
    ),
    (
        "entity.member_removed",
        "Records left entities that survived. Aggregated per run. Paired with \
         `member_added` this is the honest description of a re-resolution: the \
         partition moved, and these are the two directions it moved in.",
    ),
    (
        "entity.merged",
        "Entities were merged into one. Aggregated per run. The event a \
         subscriber most often wants, and the one a tenant could previously \
         subscribe to and wait forever for — it was the worked example in this \
         catalog's own reason for existing.",
    ),
    (
        "entity.split",
        "An entity separated into several. Aggregated per run. Fires for a \
         steward `never` assertion taking effect and for a re-resolution the \
         corpus no longer supports, which are the same fact to a subscriber.",
    ),
    (
        "entity.retired",
        "Entities stopped existing — every member moved elsewhere. Aggregated \
         per run. A subscriber holding a reference to one needs to know it is \
         now a tombstone rather than absent.",
    ),
    (
        "entity.write_back",
        "A steward's resolution was applied and this is the resulting master \
         record, with its members — the outbound write-back (O4). Deliberately \
         NOT aggregated, unlike the `entity.*` events above: a write-back's \
         volume is bounded by resolutions a human applied rather than by corpus \
         size, and the receiving system needs the RECORD, not a count it would \
         then have to fetch. Fires once per affected entity, so a `no_match` \
         that separates a pair delivers both.",
    ),
    (
        "results.delivered",
        "A run's results reached a destination (#1607): every result kind a \
         destination binding names — golden records, duplicate groups, lineage, \
         entity events — is at its key with its manifest beside it. One event \
         per destination per run, carrying the `binding_id`, the `run_id` and \
         `snapshot`, and each object's `location`, `manifest`, rows and \
         SHA-256, so a subscriber can load the files without listing the \
         bucket.",
    ),
    (
        "results.delivery_failed",
        "A delivery attempt left a result kind undelivered. Carries each \
         failure's kind, `location` and `error_class` — `access` when the \
         destination refused this system (the connection's health says so too), \
         `conflict` when another delivery's object holds the key, `transient` \
         for a failure worth retrying — and `links.deliveries`, the journal a \
         retry starts from. The run itself is unaffected.",
    ),
];

// Deliberately NOT listed: `job.running`. The dispatcher marks a job running
// but never emits for it, and listing an event nothing fires is the exact bug
// this catalog exists to prevent. Add it here when something emits it, not
// before.
//
// Also deliberately NOT listed: `entity.edge_cut`. `edge_cut` is in the
// ledger's own kind list (`er_schema::model::EVENT_TYPES`) but nothing writes
// it — the `cut_edges` relation has no producer either — so it falls under the
// same rule as `job.running`. `dispatcher::entity_event_name` returns `None`
// for it and logs the count, so if it ever gains a writer that shows up as an
// operator-visible line rather than as events quietly never arriving.

/// Whether `event_type` is one this system can actually emit.
#[must_use]
pub fn is_known_event(event_type: &str) -> bool {
    EVENT_CATALOG.iter().any(|(name, _)| *name == event_type)
}

/// The catalog as a JSON array, for the discovery endpoint.
#[must_use]
pub fn catalog_json() -> Value {
    Value::Array(
        EVENT_CATALOG
            .iter()
            .map(|(name, description)| json!({ "event": name, "description": description }))
            .collect(),
    )
}

/// How many times a delivery is attempted before it is given up on. Six with
/// the backoff in `webhook_delivery/update/settle.sql` spans about ten minutes,
/// which covers a subscriber restart without keeping a dead endpoint in the
/// queue for hours.
pub const MAX_DELIVERY_ATTEMPTS: i64 = 6;

/// The header carrying the payload signature: `sha256=<hex>` (GitHub-style, so
/// a subscriber recomputes HMAC-SHA256 over the raw body to authenticate it).
pub const SIGNATURE_HEADER: &str = "X-ER-Signature";

type HmacSha256 = Hmac<Sha256>;

/// `sha256=<hex HMAC-SHA256(secret, body)>` for the delivered `body`.
#[must_use]
pub fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// How long a single delivery may take before it is abandoned. A subscriber
/// that accepts the connection and then stalls would otherwise hold a
/// dispatcher thread for `reqwest`'s default, which is forever.
const DELIVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The HTTP client every webhook delivery must use.
///
/// `reqwest::Client::new()` follows up to ten redirects, which is a complete
/// bypass of the URL guard: register `https://public.example/` and have it 302
/// to `http://169.254.169.254/latest/meta-data/`, and the guard only ever
/// inspected the first hop. Redirects are therefore refused outright rather
/// than re-checked per hop — a webhook endpoint has no reason to redirect, so
/// the simpler rule is also the right one, and a 3xx surfaces as a status the
/// tenant can see instead of a silent fetch somewhere else.
///
/// `egress_guard.rs` forbids `reqwest::Client::new()` anywhere in this crate's
/// sources so a future caller cannot quietly reintroduce the default policy.
#[must_use]
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(DELIVERY_TIMEOUT)
        .build()
        // The builder only fails on TLS backend initialisation, which would
        // break every outbound request anyway; falling back to the default
        // would silently restore redirect-following, so this must not be
        // papered over.
        .expect("a reqwest client with redirects disabled")
}

/// POST `body` to `url` with the signature + JSON content-type headers.
async fn post(
    http: &reqwest::Client,
    url: &str,
    body: Vec<u8>,
    signature: &str,
) -> Result<u16, String> {
    let resp = http
        .post(url)
        .header(SIGNATURE_HEADER, signature)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    Ok(resp.status().as_u16())
}

/// Record an event for every active webhook subscribed to `event_type`, and
/// return without sending anything.
///
/// `dataset_id` is the dataset the event came from, and it does two things:
/// it is recorded on each delivery row as provenance, and it decides who hears
/// the event at all — a subscription scoped to a dataset (#1609) is a target
/// only for that dataset's events, while an org-wide one is a target for every
/// event, including one with no dataset.
///
/// This used to POST inline and every caller discarded the result with
/// `let _ =`, so a subscriber that was unreachable for a moment missed the
/// event **permanently** and nobody — tenant or operator — could find out: the
/// per-target outcomes were computed and thrown away. Now the event lands in
/// `webhook_deliveries` before any network call, and [`drain_once`] delivers it
/// with retries.
///
/// The body is built and stored once, here, rather than rebuilt per attempt:
/// a retry has to deliver the same bytes the signature is computed over, and
/// the log has to show what was actually sent.
///
/// Returns one row per subscriber that will be attempted (empty when none
/// subscribe).
///
/// # Errors
/// Propagates the Postgres subscriber lookup or insert error. Unlike the old
/// inline path this one CAN fail meaningfully — failing to record an event is
/// worth knowing about, where failing to reach one subscriber is not.
pub async fn emit(
    pg_client: &impl tokio_postgres::GenericClient,
    org_id: &str,
    dataset_id: Option<&str>,
    org_name: &str,
    event_type: &str,
    data: &Value,
) -> Result<Vec<er_entities::webhook_delivery::WebhookDelivery>, tokio_postgres::Error> {
    let targets = pg::webhooks_for_delivery(pg_client, org_id, dataset_id, event_type).await?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }

    let mut body_doc = json!({ "event": event_type, "org": org_name });
    if let (Some(obj), Some(extra)) = (body_doc.as_object_mut(), data.as_object()) {
        for (k, v) in extra {
            obj.insert(k.clone(), v.clone());
        }
    }

    let mut queued = Vec::with_capacity(targets.len());
    for (webhook_id, _url, _secret) in targets {
        let row = er_entities::webhook_delivery::create::enqueue(
            pg_client,
            &er_ids::new_v7(),
            org_id,
            dataset_id,
            &webhook_id,
            event_type,
            &body_doc,
            MAX_DELIVERY_ATTEMPTS,
        )
        .await?;
        queued.extend(row);
    }
    Ok(queued)
}

/// Deliver one due outbox row, with retries. `Ok(None)` when nothing is due.
///
/// The drainer, not the emit site, is where the network lives. That split is
/// what makes a transient failure recoverable: the event is already durable, so
/// a 500 or a refused connection becomes a backoff rather than a loss.
///
/// Classification decides retry-or-give-up, and getting it wrong wastes either
/// deliveries or minutes:
///   * 2xx — delivered, terminal.
///   * 408 / 429 / 5xx, or a transport error — retryable; `settle` applies the
///     backoff and `max_attempts` decides when to stop.
///   * any other 4xx — the subscriber is rejecting the request itself and will
///     reject it identically five more times, so fail now.
///   * refused by the outbound-URL guard — never retryable. Re-checked here
///     and not only at registration, because a hostname that resolved to a
///     public address when the webhook was created can resolve to a private one
///     now; that is DNS rebinding, and a registration-time-only guard does
///     nothing about it.
///
/// # Errors
/// Propagates a Postgres claim/settle failure. A delivery failure is recorded,
/// never propagated — one dead endpoint must not stop the queue.
pub async fn drain_once(
    pg_client: &tokio_postgres::Client,
    http: &reqwest::Client,
) -> Result<Option<Delivered>, tokio_postgres::Error> {
    drain_once_with_egress(pg_client, http, crate::urlguard::Egress::Guarded).await
}

/// What one drained attempt did.
#[derive(Debug)]
pub struct Delivered {
    pub delivery_id: String,
    pub webhook_id: String,
    pub state: String,
    pub status: Option<u16>,
    pub error: Option<String>,
}

/// [`drain_once`] with the outbound-URL guard made explicit.
///
/// `Egress::Unguarded` exists for ONE caller — the delivery integration test,
/// which has to POST to a listener on `127.0.0.1` to observe that a delivery
/// really happens. `tests/egress_guard.rs` fails if any file under
/// `er-server/src` names this function or `Egress::Unguarded`, so the seam
/// cannot quietly become a production path. There is deliberately no
/// environment variable or config flag: a guard that configuration can switch
/// off is a guard that gets found off.
///
/// # Errors
/// Propagates a Postgres claim/settle failure.
#[doc(hidden)]
pub async fn drain_once_with_egress(
    pg_client: &tokio_postgres::Client,
    http: &reqwest::Client,
    egress: crate::urlguard::Egress,
) -> Result<Option<Delivered>, tokio_postgres::Error> {
    let Some(delivery) = er_entities::webhook_delivery::update::claim(pg_client)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };

    // The subscriber's URL and secret are read at delivery time, so rotating a
    // secret or correcting a URL takes effect on the next attempt rather than
    // being frozen into the queued row.
    let Some((url, secret)) = pg::webhook_endpoint(pg_client, &delivery.webhook_id).await? else {
        let settled = settle(
            pg_client,
            &delivery.id,
            false,
            false,
            None,
            Some("the subscription no longer exists"),
        )
        .await?;
        return Ok(Some(Delivered {
            delivery_id: delivery.id,
            webhook_id: delivery.webhook_id,
            state: settled,
            status: None,
            error: Some("the subscription no longer exists".to_string()),
        }));
    };

    let body = serde_json::to_vec(&delivery.payload).unwrap_or_default();

    if let Err(rejection) = crate::urlguard::check(&url, egress).await {
        let error = format!("refused: {rejection}");
        let settled = settle(pg_client, &delivery.id, false, false, None, Some(&error)).await?;
        return Ok(Some(Delivered {
            delivery_id: delivery.id,
            webhook_id: delivery.webhook_id,
            state: settled,
            status: None,
            error: Some(error),
        }));
    }

    let signature = sign(&secret, &body);
    let (delivered, retryable, status, error) = match post(http, &url, body, &signature).await {
        Ok(code) if (200..300).contains(&code) => (true, false, Some(code), None),
        Ok(code) => {
            let retryable = code == 408 || code == 429 || (500..600).contains(&code);
            (false, retryable, Some(code), Some(format!("HTTP {code}")))
        }
        Err(e) => (false, true, None, Some(e)),
    };
    let settled = settle(
        pg_client,
        &delivery.id,
        delivered,
        retryable,
        status,
        error.as_deref(),
    )
    .await?;
    Ok(Some(Delivered {
        delivery_id: delivery.id,
        webhook_id: delivery.webhook_id,
        state: settled,
        status,
        error,
    }))
}

/// Record the attempt's outcome, returning the resulting state.
async fn settle(
    pg_client: &tokio_postgres::Client,
    delivery_id: &str,
    delivered: bool,
    retryable: bool,
    status: Option<u16>,
    error: Option<&str>,
) -> Result<String, tokio_postgres::Error> {
    let rows = er_entities::webhook_delivery::update::settle(
        pg_client,
        delivered,
        retryable,
        status.map(i64::from),
        error,
        delivery_id,
    )
    .await?;
    Ok(rows
        .into_iter()
        .next()
        .map_or_else(|| "failed".to_string(), |r| r.state))
}

/// Drain until nothing is due, up to `budget` attempts. Returns how many were
/// settled.
///
/// Bounded on purpose: this rides the dispatcher loop, and an unbounded drain
/// would let a large backlog starve job dispatch. Whatever is left is still due
/// on the next pass.
///
/// # Errors
/// Propagates a Postgres claim/settle failure.
pub async fn drain(
    pg_client: &tokio_postgres::Client,
    http: &reqwest::Client,
    budget: usize,
) -> Result<usize, tokio_postgres::Error> {
    let mut settled = 0;
    for _ in 0..budget {
        if drain_once(pg_client, http).await?.is_none() {
            break;
        }
        settled += 1;
    }
    Ok(settled)
}

/// A `job.*` event's `data` (#1232): the job, plus what a subscriber needs to
/// fetch the results WITHOUT a second lookup. A succeeded run names its
/// `run_id` and the `snapshot` holding its results, with links that read
/// exactly that snapshot; a succeeded export names its `export_id`, snapshot
/// and status/download links. Links are paths relative to the API origin.
///
/// The recovery path for a missed delivery is the same data by polling:
/// `GET …/runs` serves each run's `snapshot` (#1229), and `GET …/exports/{id}`
/// an export's state, so nothing has to re-run.
#[must_use]
pub fn job_event_data(
    job: &crate::Job,
    org: &str,
    dataset: Option<&str>,
    run_snapshot: Option<i64>,
) -> serde_json::Value {
    let mut data = json!({
        "job_id": job.id,
        "kind": job.kind,
        "state": job.state,
    });
    let Some(ds) = dataset else {
        return data;
    };
    let base = format!("/v1/orgs/{org}/datasets/{ds}");
    let succeeded = job.state == "succeeded";
    let is_run = matches!(
        job.kind.as_str(),
        "run_all_full" | "run_all_incremental" | "correct" | "apply_corrections"
    );
    if is_run {
        data["run_id"] = json!(job.run_id.as_deref().unwrap_or(&job.id));
        if let (true, Some(snapshot)) = (succeeded, run_snapshot) {
            data["snapshot"] = json!(snapshot);
            data["links"] = json!({
                "golden_records": format!("{base}/golden-records?snapshot={snapshot}"),
                "duplicates": format!("{base}/duplicates?snapshot={snapshot}"),
                "runs": format!("{base}/runs"),
            });
        }
    } else if job.kind == "export" {
        data["export_id"] = json!(job.id);
        if let Some(snapshot) = job
            .params
            .get("snapshot")
            .and_then(serde_json::Value::as_i64)
        {
            data["snapshot"] = json!(snapshot);
        }
        let status = format!("{base}/exports/{}", job.id);
        data["links"] = if succeeded {
            json!({ "status": status, "download": format!("{status}/download") })
        } else {
            json!({ "status": status })
        };
    }
    data
}

/// Record the `job.<state>` event for a settled job against the org's
/// subscribers. Delivery happens later, in [`drain_once`].
///
/// # Errors
/// Propagates the Postgres subscriber lookup or insert error.
pub async fn emit_job_event(
    pg_client: &impl tokio_postgres::GenericClient,
    job: &crate::Job,
    run_snapshot: Option<i64>,
) -> Result<Vec<er_entities::webhook_delivery::WebhookDelivery>, tokio_postgres::Error> {
    let event_type = format!("job.{}", job.state);
    // Subscribers key on the org's id; the payload names the org (the public
    // handle), resolved from the job's org_id.
    let org_name = er_entities::org::read::by_id(pg_client, &job.org_id)
        .await?
        .into_iter()
        .next()
        .map_or_else(|| job.org_id.clone(), |org| org.name);
    let dataset_name = match job.dataset_id.as_deref() {
        Some(id) => er_entities::dataset::read::by_id(pg_client, id)
            .await?
            .into_iter()
            .next()
            .map(|dataset| dataset.name),
        None => None,
    };
    let data = job_event_data(job, &org_name, dataset_name.as_deref(), run_snapshot);
    emit(
        pg_client,
        &job.org_id,
        job.dataset_id.as_deref(),
        &org_name,
        &event_type,
        &data,
    )
    .await
}

#[cfg(test)]
mod job_event_data_tests {
    //! #1232: a `job.*` payload carries what a subscriber needs to fetch the
    //! results, and nothing it would have to guess.
    use super::job_event_data;
    use serde_json::json;

    fn job(kind: &str, state: &str, params: serde_json::Value) -> crate::Job {
        let at = "2026-01-02T03:04:05Z".parse().expect("a fixed timestamp");
        crate::Job {
            id: "01JOB".to_string(),
            org_id: "uuid-acme".to_string(),
            dataset_id: Some("uuid-ds".to_string()),
            kind: kind.to_string(),
            params,
            state: state.to_string(),
            priority: 0,
            idempotency_key: None,
            run_id: Some("01RUN".to_string()),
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
    fn a_succeeded_run_links_the_snapshot_holding_its_results() {
        let data = job_event_data(
            &job("run_all_full", "succeeded", json!({})),
            "acme",
            Some("default"),
            Some(41),
        );
        assert_eq!(
            data,
            json!({
                "job_id": "01JOB",
                "kind": "run_all_full",
                "state": "succeeded",
                "run_id": "01RUN",
                "snapshot": 41,
                "links": {
                    "golden_records": "/v1/orgs/acme/datasets/default/golden-records?snapshot=41",
                    "duplicates": "/v1/orgs/acme/datasets/default/duplicates?snapshot=41",
                    "runs": "/v1/orgs/acme/datasets/default/runs",
                },
            })
        );
    }

    #[test]
    fn a_failed_run_names_itself_and_promises_no_results() {
        let data = job_event_data(
            &job("run_all_full", "failed", json!({})),
            "acme",
            Some("default"),
            None,
        );
        assert_eq!(data["run_id"], "01RUN");
        assert!(data.get("snapshot").is_none() && data.get("links").is_none());
    }

    #[test]
    fn an_export_links_its_download_only_once_it_succeeded() {
        let params = json!({"kind": "golden", "format": "csv", "snapshot": 7});
        let done = job_event_data(
            &job("export", "succeeded", params.clone()),
            "acme",
            Some("default"),
            None,
        );
        assert_eq!(done["export_id"], "01JOB");
        assert_eq!(done["snapshot"], 7);
        assert_eq!(
            done["links"]["download"],
            "/v1/orgs/acme/datasets/default/exports/01JOB/download"
        );
        let failed = job_event_data(
            &job("export", "failed", params),
            "acme",
            Some("default"),
            None,
        );
        assert_eq!(
            failed["links"],
            json!({ "status": "/v1/orgs/acme/datasets/default/exports/01JOB" })
        );
    }

    #[test]
    fn a_job_with_no_dataset_is_the_bare_outcome() {
        let data = job_event_data(
            &job("provision", "succeeded", json!({})),
            "acme",
            None,
            None,
        );
        assert_eq!(
            data,
            json!({"job_id": "01JOB", "kind": "provision", "state": "succeeded"})
        );
    }
}
