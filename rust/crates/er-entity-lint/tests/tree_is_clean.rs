//! The committed `entities/` tree holds every rule.
//!
//! This test is why moving the conventions out of `Catalog::load_dir` is safe.
//! `load_dir` used to be the gate, so any code path that loaded a catalog got
//! the V-rules for free; now `er-entity verify` is the gate, and this test is
//! what guarantees the tree it gates over actually conforms — including for the
//! library consumers (the generator's tests, the differ's tests) that still call
//! `load_dir` directly.
//!
//! It is the entity-level analogue of `golden_read_statements_pass_every_rule`
//! in er-sql-check.

use std::path::PathBuf;

use er_entity_lint::{Severity, lint_catalog};
use er_entity_spec::Catalog;

fn entities_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities"))
}

#[test]
fn the_committed_tree_has_no_lint_errors() {
    let dir = entities_dir();
    let catalog = Catalog::load_dir(&dir).expect("the entities tree loads");
    let errors: Vec<_> = lint_catalog(&catalog, &dir)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(
        errors.is_empty(),
        "the committed entities/ tree must lint clean:\n{}",
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}
