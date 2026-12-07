//! The findings registry.
//!
//! Adding a rule is three edits and no more: write the value in one of the
//! modules below, add one line to the `COLUMN_RULES`, `CORPUS_RULES` or
//! `GRAIN_RULES` slice in this file, and add a case to `tests/fixtures.rs` (or
//! `tests/grain.rs` for a grain rule). Everything else — the
//! findings pass, the generated reference, and the doc gate — reads those slices.
//!
//! Codes are append-only. A retired rule leaves its code behind rather than
//! freeing it for reuse, so a stored finding keeps meaning what it said.
//! The next free code is **P018**.

use crate::{ColumnRule, CorpusRule, GrainRule};

pub mod blocking;
pub mod completeness;
pub mod distribution;
pub mod drift;
pub mod grain;
pub mod typing;

/// Rules that judge one column, in code order.
static COLUMN_RULES: &[&dyn ColumnRule] = &[
    &completeness::ColumnIsEmpty,
    &completeness::ColumnIsMostlyEmpty,
    &distribution::OneValueDominates,
    &distribution::PlaceholderValuesPresent,
    &distribution::NormalizationCollapsesValues,
    &typing::TextHoldsAConsistentType,
    &distribution::ColumnIsConstant,
    &distribution::IdentifierIsNotUnique,
];

/// Rules that need the whole corpus at once, in code order.
static CORPUS_RULES: &[&dyn CorpusRule] = &[
    &blocking::NoViableBlockingKey,
    &blocking::BestBlockingKey,
    &drift::FillRateDropped,
    &drift::ColumnSetChanged,
];

/// Rules that judge one source against the dataset's grain, in code order.
static GRAIN_RULES: &[&dyn GrainRule] = &[
    &grain::RecordKeyIsUnique,
    &grain::RecordKeyIsDeliveredAndPopulated,
    &grain::RowsAreAtTheDatasetGrain,
    &grain::EachAttributeHasOneColumn,
    &grain::MappedColumnsAreDelivered,
];

/// Every column-scoped rule.
#[must_use]
pub fn column_rules() -> &'static [&'static dyn ColumnRule] {
    COLUMN_RULES
}

/// Every corpus-scoped rule.
#[must_use]
pub fn corpus_rules() -> &'static [&'static dyn CorpusRule] {
    CORPUS_RULES
}

/// Every source-grain rule.
#[must_use]
pub fn grain_rules() -> &'static [&'static dyn GrainRule] {
    GRAIN_RULES
}
