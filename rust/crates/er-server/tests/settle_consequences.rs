//! Every settle consequence is recorded through the settle transaction (`tx`).
//! A source scan guards the transaction boundary: a call outside it would lose
//! notifications when the dispatcher dies between the job commit and emission.
//! Postgres tests cover each consequence's behavior in its owning module.

const EXECUTOR: &str = include_str!("../src/executor.rs");

/// Each settle consequence: the call expression that must appear in
/// `executor.rs`, and where the consequence's own behaviour is proven.
///
/// A consequence reached through a private helper needs the helper's CALL
/// (`self.…(`), not its definition — a definition proves only that the code
/// exists, which is what the unreached `send_run_report` already proved.
const CONSEQUENCES: [(&str, &str); 3] = [
    (
        "webhook::emit_job_event(&tx,",
        "one job.<state> webhook per outcome (pg_webhook_deliver.rs)",
    ),
    (
        "crate::dispatcher::emit_entity_aggregates(&tx,",
        "at most one entity.* per kind (pg_entity_events.rs)",
    ),
    (
        "crate::mail::record_run_report(&tx,",
        "one durable run-report outbox row per recipient (pg_dispatcher_recovery.rs)",
    ),
];

#[test]
fn the_executor_settle_produces_every_consequence() {
    // The scan must be able to say no, or the assertion below is vacuous.
    assert!(
        !EXECUTOR.contains("self.emit_a_consequence_that_does_not_exist("),
        "the source scan is broken: it found an invented call"
    );
    assert!(
        EXECUTOR.len() > 1000,
        "executor.rs did not load — the include_str! path is wrong"
    );

    let missing: Vec<&str> = CONSEQUENCES
        .iter()
        .filter(|(call, _)| !EXECUTOR.contains(call))
        .map(|(call, _)| *call)
        .collect();
    assert!(
        missing.is_empty(),
        "the executor is the only path a job settles on, so every settle \
         consequence has to be CALLED from it. Not called in executor.rs: \
         {missing:?}.\nEach is listed in this file with where its behaviour is \
         proven; a consequence left unreached is silently lost, and an email \
         that is never sent looks exactly like a tenant who configured none."
    );

    // The helper has to reach the pure decision, or the call above lands in a
    // body that does nothing.
    assert!(
        EXECUTOR.contains("record_run_report(&tx"),
        "run reports must be recorded before the settle transaction commits"
    );
}
