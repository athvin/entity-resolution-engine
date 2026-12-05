//! Measuring a source against its dataset's grain (#1612).
//!
//! The rules live in `er_profile::rules::grain` and judge plain data; this is
//! the half that reads the lake to produce that data. It answers three
//! questions about a source's LATEST delivery in `raw_records`:
//!
//! * which columns did it carry;
//! * is the column the mapping names as `record_id_column` populated and unique
//!   inside that delivery;
//! * how often does the column identifying one entity at the dataset's grain
//!   (a domain or company name for an account, an email for a person) repeat.
//!
//! The latest delivery and not the whole source: `raw_records` is append-only
//! and keeps every version of every record, so the same key in two deliveries
//! is an update. Only a key repeating inside one delivery collapses two rows.
//!
//! Every read is a scratch query over a snapshot-pinned temp view, the same
//! shape the profile's raw flattening uses — the delivered keys are discovered
//! from the payload rather than declared, so no fixed statement could name
//! them. Values never leave SQL: the queries return counts, and the column
//! names they return are delivered headers.

use anyhow::{Context, Result};
use dedupe_core::session::Session;
use er_config::{EntityType, SourceSpec};
use er_profile::{DeliveryMeasure, Finding, Grain, GrainColumnMeasure, GrainContext};

/// The grain an entity type resolves to.
#[must_use]
pub fn grain_of(entity_type: EntityType) -> Grain {
    match entity_type {
        EntityType::Person => Grain::Person,
        EntityType::Account => Grain::Account,
    }
}

/// A SQL string literal.
fn lit(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// The first cell of the first row, parsed as a count.
fn count(rows: &[Vec<String>], index: usize) -> i64 {
    rows.first()
        .and_then(|r| r.get(index))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Measure `source`'s latest delivery against `spec` and the grain.
///
/// `None` when nothing has been delivered for the source — `raw_records` does
/// not exist yet, or holds no live row of this source — which the rules read
/// as "not measured" rather than "clean".
///
/// # Errors
/// Propagates the lake reads.
pub fn measure_delivery(
    session: &Session,
    snapshot: i64,
    source: &str,
    spec: &SourceSpec,
    grain: Grain,
) -> Result<Option<DeliveryMeasure>> {
    if !session
        .lake_table_exists("raw_records")
        .context("checking for raw_records")?
    {
        return Ok(None);
    }
    let raw = session
        .register_lake_table_at_version("raw_records", "__grain_raw", snapshot)
        .with_context(|| format!("opening raw_records at snapshot {snapshot}"))?;
    let live = format!(
        "source_system = {} and payload is not null and not is_deleted",
        lit(source)
    );
    let batch = session.query_scratch_strings(&format!(
        "select ingest_batch_id from {raw} where {live} \
         order by ingested_at desc, ingest_batch_id desc limit 1",
        raw = raw.physical
    ))?;
    let Some(batch) = batch.first().and_then(|r| r.first()).cloned() else {
        return Ok(None);
    };
    let delivery = format!("{live} and ingest_batch_id = {}", lit(&batch));

    let rows = count(
        &session.query_scratch_strings(&format!(
            "select count(*) from {raw} where {delivery}",
            raw = raw.physical
        ))?,
        0,
    );
    if rows == 0 {
        return Ok(None);
    }
    let columns: Vec<String> = session
        .query_scratch_strings(&format!(
            "select distinct key from (
                 select unnest(json_keys(payload)) as key from {raw} where {delivery}
             ) order by key",
            raw = raw.physical
        ))?
        .into_iter()
        .filter_map(|r| r.into_iter().next())
        .collect();
    let has = |column: &str| columns.iter().any(|c| c == column);

    // The key, trimmed: ingest keys on the raw cell, but a key that differs
    // only by surrounding whitespace is a typing accident, not a second
    // record, and counting it as distinct would hide exactly the collision
    // this exists to report.
    let (mut key_blank_rows, mut duplicated_keys, mut rows_in_duplicated_keys) = (0, 0, 0);
    if has(&spec.record_id_column) {
        let stats = session.query_scratch_strings(&format!(
            "with k as (
                 select nullif(trim(json_extract_string(payload, {key})), '') as v
                 from {raw} where {delivery}
             ), repeated as (
                 select v, count(*) as n from k where v is not null group by v having count(*) > 1
             )
             select (select count(*) from k where v is null),
                    (select count(*) from repeated),
                    (select cast(coalesce(sum(n), 0) as bigint) from repeated)",
            key = lit(&spec.record_id_column),
            raw = raw.physical
        ))?;
        key_blank_rows = count(&stats, 0);
        duplicated_keys = count(&stats, 1);
        rows_in_duplicated_keys = count(&stats, 2);
    }

    let mut grain_columns = Vec::new();
    for attribute in grain.key_attributes() {
        let Some(column) = spec.columns.get(*attribute) else {
            continue;
        };
        if !has(column) {
            continue;
        }
        // Case-folded and trimmed, so "Acme" and "ACME " are one company: the
        // question is how many rows describe the same entity, and a spelling
        // difference that standardization will erase is not a second one.
        let stats = session.query_scratch_strings(&format!(
            "select count(v), count(distinct v) from (
                 select nullif(lower(trim(json_extract_string(payload, {col}))), '') as v
                 from {raw} where {delivery}
             )",
            col = lit(column),
            raw = raw.physical
        ))?;
        grain_columns.push(GrainColumnMeasure {
            attribute: (*attribute).to_string(),
            column: column.clone(),
            populated_rows: count(&stats, 0),
            distinct_values: count(&stats, 1),
        });
    }

    Ok(Some(DeliveryMeasure {
        batch,
        rows,
        columns,
        key_blank_rows,
        duplicated_keys,
        rows_in_duplicated_keys,
        grain_columns,
    }))
}

/// Every grain finding for one source.
///
/// `repeated_attributes` comes from the document text (see
/// `er_config::repeated_source_attributes`); a caller holding only a parsed
/// config passes an empty slice.
#[must_use]
pub fn source_findings(
    grain: Grain,
    source: &str,
    spec: &SourceSpec,
    repeated_attributes: &[(String, Vec<String>)],
    delivery: Option<&DeliveryMeasure>,
) -> Vec<Finding> {
    let mapping: Vec<(String, String)> = spec
        .columns
        .iter()
        .map(|(a, c)| (a.clone(), c.clone()))
        .collect();
    er_profile::grain_findings(&GrainContext {
        grain,
        source,
        record_id_column: &spec.record_id_column,
        mapping: &mapping,
        repeated_attributes,
        delivery,
    })
}
