//! The connector (#1848): the one process that reaches into a customer's AWS
//! account, and everything it does there.
//!
//! An S3 connection is read or written by assuming the CUSTOMER's role with
//! the connection's external id. Exactly one identity may do that: the
//! connector role, `er-<env>-connector-pod`, which EKS Pod Identity hands to
//! the dispatcher's ServiceAccount with session tags OFF. Tags had to go:
//! Pod Identity's tags are transitive, so a chained `AssumeRole` from a tagged
//! session also needs `sts:TagSession`, and every customer test was refused
//! for it (#1848's CloudTrail). Tenant runner roles cannot drop their tags —
//! their trust conditions on them — and they evaluate tenant SQL besides, so
//! they hold no cross-account grant at all; nor does er-api, which serves the
//! internet-facing API.
//!
//! So the dispatcher is the connector, and this module is what it runs beside
//! the job loop, on connections of its own:
//!
//! - **checks** — answers `POST …/connections/{id}/test` for an S3 connection.
//!   The API writes a `connection_checks` row and waits; this lane claims it
//!   within [`CHECK_POLL`], runs the test and writes the outcome, which is
//!   also the connection's health. Its own task, so a long transfer or a busy
//!   job loop never keeps the button waiting.
//! - **transfers** — the S3 ingress poll ([`crate::dispatcher::s3_poll_tick`],
//!   once every [`S3_POLL_EVERY`]) and the delivery push
//!   ([`crate::result_delivery::PUSH_TASK`]), which the job loop's control pass
//!   leaves for it. A push streams a staged artifact to the customer's bucket
//!   and can take a while; here it holds up nothing but the next push.
//!
//! Nothing here opens a lake or runs tenant SQL. Every role assumption still
//! goes through [`crate::connections::s3_client`], which refuses an external
//! id this system did not generate (#1767).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio_postgres::Client;

use crate::connections::CheckOutcome;

/// How often the checks lane looks for a waiting test.
pub const CHECK_POLL: Duration = Duration::from_millis(250);

/// How long the API waits for the connector's answer before saying it did
/// not come. A test is one STS call and one listing, a few seconds at worst.
pub const CHECK_WAIT: Duration = Duration::from_secs(25);

/// How old a waiting test may be and still be run. Past this its caller has
/// stopped waiting, and running it late would only overwrite the connection's
/// health with an answer nobody asked for any more.
pub const CHECK_FRESH_SECS: i64 = 60;

/// How often the S3 ingress poll sweeps (E9c). Slower than the scheduler tick
/// on purpose: each sweep is one billed listing per configured source, and
/// what it waits for — a person or a nightly export dropping a file — does not
/// happen on a twenty-second cadence.
pub const S3_POLL_EVERY: Duration = Duration::from_secs(60);

/// How long an idle transfers lane sleeps between looks for a push.
const TRANSFER_IDLE: Duration = Duration::from_secs(1);

/// How long a lane waits before reconnecting after its Postgres connection
/// failed.
const RECONNECT_AFTER: Duration = Duration::from_secs(5);

/// How many old test requests one purge removes.
const PURGE_BATCH: i64 = 500;

/// Answer every waiting connection test, oldest first. Returns how many.
///
/// # Errors
/// A Postgres failure claiming or finishing a request. The test itself never
/// fails this: its outcome, refusals included, is the answer.
pub async fn check_pass(client: &Client) -> Result<usize, tokio_postgres::Error> {
    let mut answered = 0;
    loop {
        let Some(check) = er_entities::connection_check::update::claim(client, CHECK_FRESH_SECS)
            .await?
            .into_iter()
            .next()
        else {
            return Ok(answered);
        };
        let outcome = test_s3(client, &check.org_id, &check.connection_id).await;
        // The connection's health first: the API reads the request row, and
        // a caller who sees the answer and then the connection must find them
        // in agreement.
        er_entities::connection::update::record_check(
            client,
            outcome.ok,
            &outcome.detail,
            &check.org_id,
            &check.connection_id,
        )
        .await?;
        er_entities::connection_check::update::finish(
            client,
            outcome.ok,
            &outcome.detail,
            &check.id,
        )
        .await?;
        tracing::info!(er.connection_id = %check.connection_id, ok = outcome.ok, "the connector answered a connection test");
        answered += 1;
    }
}

/// The test itself: the connection as it is stored now, its external id
/// refused if this system did not issue it or another connection holds it
/// (#1767), then the role assumed and the prefix listed.
async fn test_s3(client: &Client, org_id: &str, connection_id: &str) -> CheckOutcome {
    let failed = |detail: String| CheckOutcome { ok: false, detail };
    let connection = match crate::pg::get_connection(client, org_id, connection_id).await {
        Ok(Some(connection)) => connection,
        Ok(None) => return failed("the connection no longer exists".to_string()),
        Err(e) => {
            return failed(format!(
                "the connection could not be read: {}",
                crate::errfmt::chain(&e)
            ));
        }
    };
    if connection.provider != "s3" {
        return failed(format!(
            "a {} connection is not tested by the connector",
            connection.provider
        ));
    }
    let settings = match crate::connections::s3_settings_stored(&connection.settings) {
        Ok(settings) => settings,
        Err(m) => return failed(format!("the stored settings are invalid: {m}")),
    };
    match crate::pg::assume_refusal(client, &settings).await {
        Ok(Some(refusal)) => failed(refusal),
        Ok(None) => crate::connections::check_s3(&settings).await,
        Err(e) => failed(format!(
            "the external id could not be checked: {}",
            crate::errfmt::chain(&e)
        )),
    }
}

/// Send every delivery push waiting under `epoch`, one at a time. Returns
/// whether any ran.
///
/// The row is claimed with `claim_connector` and run exactly as the job
/// loop's control pass runs any other control row — the same order, the same
/// finish and retry — so adoption, cancellation and the job's settle see
/// nothing special about it.
///
/// # Errors
/// A Postgres failure claiming a row.
pub async fn push_pass(
    client: &mut Client,
    epoch: &str,
    egress: crate::urlguard::Egress,
) -> Result<bool, tokio_postgres::Error> {
    let mut worked = false;
    loop {
        let Some(row) = er_entities::task_instance::update::claim_connector(
            &*client,
            epoch,
            crate::result_delivery::PUSH_TASK,
        )
        .await?
        .into_iter()
        .next() else {
            return Ok(worked);
        };
        worked = true;
        Box::pin(crate::executor::run_control_row(
            client,
            epoch,
            row,
            // The push needs neither: it provisions nothing and calls no model.
            &Ok(None),
            egress,
            &crate::ai_review::Availability::default(),
        ))
        .await;
    }
}

/// Run the connector beside the job loop until `term` is set: the checks lane
/// and the transfers lane, each on its own Postgres connection. `epoch` is the
/// executor's, under which delivery pushes are claimed; `None` (no executor)
/// leaves pushes unclaimed, as every other task is in that process.
///
/// Returns once both lanes have stopped. The transfers lane finishes the push
/// in flight first, which the dispatcher's termination grace bounds.
pub async fn run(dsn: String, epoch: Option<String>, term: Arc<AtomicBool>) {
    let checks = tokio::spawn(lane(dsn.clone(), Arc::clone(&term), Lane::Checks));
    let transfers = tokio::spawn(lane(dsn, term, Lane::Transfers { epoch }));
    let _ = checks.await;
    let _ = transfers.await;
}

enum Lane {
    Checks,
    Transfers { epoch: Option<String> },
}

/// One lane: connect, run passes until `term`, and reconnect after a Postgres
/// failure rather than leave tests unanswered or deliveries unsent.
async fn lane(dsn: String, term: Arc<AtomicBool>, lane: Lane) {
    let name = match lane {
        Lane::Checks => "checks",
        Lane::Transfers { .. } => "transfers",
    };
    let mut next_ingress = tokio::time::Instant::now();
    let mut next_purge = tokio::time::Instant::now();
    while !term.load(Ordering::SeqCst) {
        let mut client = match crate::pg::connect(&dsn).await {
            Ok(client) => client,
            Err(e) => {
                tracing::warn!(er.lane = name, error = %crate::errfmt::chain(&e), "the connector could not reach the control plane; retrying");
                tokio::time::sleep(RECONNECT_AFTER).await;
                continue;
            }
        };
        let _ = crate::pg::set_actor(&client, "er-connector").await;
        tracing::info!(er.lane = name, "the connector is up");
        let failed = loop {
            if term.load(Ordering::SeqCst) {
                break None;
            }
            let pass = match &lane {
                Lane::Checks => {
                    if tokio::time::Instant::now() >= next_purge {
                        next_purge = tokio::time::Instant::now() + Duration::from_secs(3600);
                        if let Err(e) =
                            er_entities::connection_check::delete::purge(&client, PURGE_BATCH).await
                        {
                            tracing::warn!(error = %e, "purging old connection tests failed");
                        }
                    }
                    check_pass(&client).await.map(|n| n > 0)
                }
                Lane::Transfers { epoch } => {
                    let mut worked = false;
                    if tokio::time::Instant::now() >= next_ingress {
                        next_ingress = tokio::time::Instant::now() + S3_POLL_EVERY;
                        match crate::dispatcher::s3_poll_tick(&client).await {
                            Ok(0) => {}
                            Ok(n) => {
                                worked = true;
                                tracing::info!(count = n, "s3 auto-ingest landed objects");
                            }
                            // One tenant's misconfigured bucket must not stop
                            // another's pushes: logged, and the next sweep
                            // retries.
                            Err(e) => tracing::warn!(error = %e, "an s3 auto-ingest tick failed"),
                        }
                    }
                    match epoch {
                        Some(epoch) => Box::pin(push_pass(
                            &mut client,
                            epoch,
                            crate::urlguard::Egress::Guarded,
                        ))
                        .await
                        .map(|pushed| worked || pushed),
                        None => Ok(worked),
                    }
                }
            };
            match pass {
                Ok(true) => {}
                Ok(false) => {
                    tokio::time::sleep(match lane {
                        Lane::Checks => CHECK_POLL,
                        Lane::Transfers { .. } => TRANSFER_IDLE,
                    })
                    .await;
                }
                Err(e) => break Some(e),
            }
        };
        match failed {
            None => break,
            Some(e) => {
                tracing::warn!(er.lane = name, error = %e, "the connector lost the control plane; reconnecting");
                tokio::time::sleep(RECONNECT_AFTER).await;
            }
        }
    }
    tracing::info!(er.lane = name, "the connector stopped");
}
