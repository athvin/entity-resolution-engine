//! Every kind the queue can hold compiles to a DAG.
//!
//! A list of kinds the scheduler will enqueue is a promise that something
//! handles them. The registry-backed check asks `JobKind::parse` and
//! `dags::dag_for`, so a missing kind is a `None` rather than a missing line of
//! text. `dag_task_coverage.rs` checks the level below this one: every task in
//! each DAG has a body.

use er_server::dags::{self, JobKind};

/// Kinds enqueued by the product but never by a schedule, so they are not in
/// `SCHEDULABLE_KINDS` and still need a destination.
const UNSCHEDULED_KINDS: [&str; 1] = ["apply_corrections"];

/// Every kind the product can enqueue, from both lists.
fn enqueueable() -> Vec<&'static str> {
    er_server::SCHEDULABLE_KINDS
        .iter()
        .chain(UNSCHEDULED_KINDS.iter())
        .copied()
        .collect()
}

#[test]
fn every_enqueueable_job_kind_compiles_to_a_dag() {
    // The mechanism must be able to say no, or every assertion below is
    // vacuously true. `parse` is the gate the whole test rests on.
    assert!(
        JobKind::parse("not_a_real_kind").is_none(),
        "the registry lookup is broken: it resolved an invented kind"
    );
    assert!(
        JobKind::parse("lake_maintain").is_some(),
        "the registry lookup is broken: it cannot resolve a kind that exists"
    );

    let mut unroutable = Vec::new();
    for kind in enqueueable() {
        match JobKind::parse(kind) {
            // Assembling it is the check: `dag_for` panics on a graph that
            // does not validate (the same call `verify_all` makes at boot), and
            // an empty graph would be a kind with nothing to execute.
            Some(parsed) => {
                let dag = dags::dag_for(parsed);
                assert!(
                    !dag.nodes.is_empty(),
                    "{kind} assembles to an EMPTY dag, so an enqueued one would \
                     settle without doing anything"
                );
            }
            None => unroutable.push(kind),
        }
    }
    assert!(
        unroutable.is_empty(),
        "these job kinds can be enqueued but `JobKind::parse` does not know \
         them, so they compile to no DAG at all: {unroutable:?}"
    );
}
