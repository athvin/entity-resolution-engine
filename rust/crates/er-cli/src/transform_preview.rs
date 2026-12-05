//! Transform preview (#1615): what a DRAFT config's cleanse rules do to a
//! source's real raw values, rule by rule, before anything is published.
//!
//! Cleanse rules (`transforms`) are single-column SQL rewrites applied to the
//! raw value before standardization. Writing one used to mean publishing it
//! and reading the next run's corpus. This answers, for a sample of one
//! source's distinct raw values of one attribute's column — most frequent
//! first —
//!
//! * the raw value and how many live records carry it;
//! * each rule's output, in order;
//! * the final value standardization would read;
//! * the standardized column(s) that value becomes.
//!
//! Nothing here renders a rule a second way. Each step is
//! [`er_standardize::transform_steps_sql`], the function the staging projection
//! itself reads its input through, and the standardized columns come from the
//! stage's own `stg_records` SQL run over the sampled rows. So "what a run
//! would standardize" is not a claim this module makes about the stage; it is
//! the stage, restricted to the rows shown.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use dedupe_core::session::Session;
use er_config::Config;

/// The most distinct values one preview returns.
pub const MAX_SAMPLE: usize = 100;

/// One distinct raw value and what the rules make of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewValue {
    /// The value as delivered; `None` when the column is absent or NULL.
    pub raw: Option<String>,
    /// Live records of the source carrying this raw value.
    pub records: i64,
    /// The source record id of one of them — the row the standardized
    /// columns below were computed from.
    pub example_record_id: String,
    /// Each rule's output, in rule order.
    pub steps: Vec<Option<String>>,
    /// What standardization reads: the last step's output, or the raw value
    /// when the attribute has no rules.
    pub final_value: Option<String>,
    /// The attribute's standardized columns, as the stage computes them.
    pub standardized: Vec<(String, Option<String>)>,
}

/// A transform preview of one source's attribute.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TransformPreview {
    pub snapshot: i64,
    /// The delivered column the attribute is mapped from.
    pub column: String,
    /// Live records of the source considered.
    pub records: i64,
    /// Distinct raw values among them; the preview shows at most the sample.
    pub distinct_values: i64,
    pub values: Vec<PreviewValue>,
}

fn lit(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn count(rows: &[Vec<String>], index: usize) -> i64 {
    rows.first()
        .and_then(|r| r.get(index))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Read a `json_object(...)` row back, keeping NULLs as `None`.
fn json_text(object: &serde_json::Value, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

/// Validate that `draft` can preview `attribute` of `source`, returning the
/// delivered column it is mapped from.
///
/// # Errors
/// An unknown source, or an attribute the source does not map — the caller's
/// mistake, said before any lake read.
pub fn mapped_column(draft: &Config, source: &str, attribute: &str) -> Result<String> {
    let Some(spec) = draft.sources.get(source) else {
        bail!("the draft declares no source {source:?}");
    };
    let Some(column) = spec.columns.get(attribute) else {
        bail!("source {source:?} maps no attribute {attribute:?}");
    };
    if er_standardize::standardized_columns(attribute, !draft.entity_type.is_person()).is_empty() {
        bail!("{attribute:?} is not a canonical attribute this dataset standardizes");
    }
    Ok(column.clone())
}

/// What one preview asks for.
pub struct PreviewRequest<'a> {
    /// The config source whose deliveries are sampled.
    pub source: &'a str,
    /// The canonical attribute whose rules are previewed.
    pub attribute: &'a str,
    /// How many distinct raw values to return, at most [`MAX_SAMPLE`].
    pub sample: usize,
    /// The dataset's nickname lexicon, which the person name normalizer reads.
    pub lexicon: &'a [(String, String)],
    /// The dataset's ignore-words rows, which an `ignore_words` rule reads.
    pub ignore_words: &'a [(String, String)],
}

/// Preview `draft`'s cleanse rules for one attribute of one source over up to
/// `sample` of the source's distinct raw values.
///
/// The lexicon and ignore words are the dataset's own, seeded into this
/// session, so an `ignore_words` rule and the person name normalizer behave as
/// they do in a run. An empty preview when the source has delivered nothing.
///
/// # Errors
/// [`mapped_column`]'s refusals, a lake read, or SQL a rule renders that the
/// engine rejects (an invalid regular expression, say).
pub fn preview_transforms(
    session: &Session,
    snapshot: i64,
    draft: &Config,
    request: &PreviewRequest<'_>,
) -> Result<TransformPreview> {
    let &PreviewRequest {
        source,
        attribute,
        sample,
        lexicon,
        ignore_words,
    } = request;
    let column = mapped_column(draft, source, attribute)?;
    let account = !draft.entity_type.is_person();
    let empty = TransformPreview {
        snapshot,
        column: column.clone(),
        ..TransformPreview::default()
    };
    if !session.lake_table_exists("raw_records")? {
        return Ok(empty);
    }
    crate::seed_lexicon(session, lexicon)?;
    crate::seed_ignore_words(session, ignore_words)?;
    let raw = session
        .register_lake_table_at_version("raw_records", "__tp_raw_all", snapshot)
        .with_context(|| format!("opening raw_records at snapshot {snapshot}"))?;

    // The source's live records: each record's latest version, tombstones and
    // payload-less rows dropped — the rows standardization would read.
    session.execute_batch(&format!(
        "drop table if exists __tp_live; create temp table __tp_live as
         select * from (
             select * from {raw} where source_system = {src}
             qualify row_number() over (
                 partition by source_record_id order by ingested_at desc, id desc) = 1
         ) where payload is not null and not is_deleted",
        raw = raw.physical,
        src = lit(source),
    ))?;
    let value_sql = er_standardize::raw_value_sql(&column);
    let totals = session.query_scratch_strings(&format!(
        "select count(*), count(distinct coalesce({value_sql}, chr(0))) from __tp_live"
    ))?;
    let records = count(&totals, 0);
    if records == 0 {
        return Ok(empty);
    }
    let limit = sample.clamp(1, MAX_SAMPLE);
    // Most frequent first: the values worth a rule are the common shapes, and
    // a sample led by singletons would hide them. The representative is the
    // lowest row id carrying the value, so the same draft previews the same
    // rows.
    session.execute_batch(&format!(
        "drop table if exists __tp_values; create temp table __tp_values as
         select v, count(*) as n, min(id) as rep from (
             select {value_sql} as v, id from __tp_live
         ) group by v order by n desc, v nulls last limit {limit};
         drop table if exists __tp_raw; create temp table __tp_raw as
         select * from __tp_live where id in (select rep from __tp_values);"
    ))?;

    // Each rule's output, cumulatively, over the representative rows.
    let steps = er_standardize::transform_steps_sql(draft, attribute, &value_sql);
    let mut parts = vec![format!("'raw', {value_sql}")];
    for (i, step) in steps.iter().enumerate() {
        parts.push(format!("'s{i}', cast({step} as varchar)"));
    }
    let mut by_rep: BTreeMap<String, (String, serde_json::Value)> = BTreeMap::new();
    for row in session.query_scratch_strings(&format!(
        "select id, source_record_id, cast(json_object({}) as varchar) from __tp_raw",
        parts.join(", ")
    ))? {
        if let [id, record_id, json] = row.as_slice() {
            let parsed: serde_json::Value =
                serde_json::from_str(json).context("reading a previewed rule output")?;
            by_rep.insert(id.clone(), (record_id.clone(), parsed));
        }
    }

    // The stage's own standardization of those rows, for this source alone.
    let mut single = draft.clone();
    single.sources.retain(|name, _| name == source);
    let stg = if account {
        er_standardize::acct_stg_records_sql(&single, "__tp_raw")
    } else {
        er_standardize::stg_records_sql(&single, "__tp_raw", crate::LEXICON)
    };
    let std_columns = er_standardize::standardized_columns(attribute, account);
    let object = std_columns
        .iter()
        .map(|c| format!("{}, cast(s.{c} as varchar)", lit(c)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut standardized: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    for row in session.query_scratch_strings(&format!(
        "select s.source_record_id, cast(json_object({object}) as varchar) from ({stg}) as s"
    ))? {
        if let [record_id, json] = row.as_slice() {
            let parsed: serde_json::Value =
                serde_json::from_str(json).context("reading a standardized preview row")?;
            standardized.insert(record_id.clone(), parsed);
        }
    }

    let mut values = Vec::new();
    for row in session.query_scratch_strings(
        "select cast(json_object('v', v, 'n', n, 'rep', rep) as varchar) from __tp_values \
         order by n desc, v nulls last",
    )? {
        let Some(json) = row.first() else { continue };
        let entry: serde_json::Value =
            serde_json::from_str(json).context("reading a sampled value")?;
        let Some(rep) = json_text(&entry, "rep") else {
            continue;
        };
        let Some((record_id, outputs)) = by_rep.get(&rep) else {
            continue;
        };
        let step_values: Vec<Option<String>> = (0..steps.len())
            .map(|i| json_text(outputs, &format!("s{i}")))
            .collect();
        let raw_value = json_text(outputs, "raw");
        let final_value = if steps.is_empty() {
            raw_value.clone()
        } else {
            step_values.last().cloned().flatten()
        };
        let std_row = standardized.get(record_id);
        values.push(PreviewValue {
            raw: raw_value,
            records: entry
                .get("n")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0),
            example_record_id: record_id.clone(),
            steps: step_values,
            final_value,
            standardized: std_columns
                .iter()
                .map(|c| ((*c).to_string(), std_row.and_then(|r| json_text(r, c))))
                .collect(),
        });
    }
    Ok(TransformPreview {
        snapshot,
        column,
        records,
        distinct_values: count(&totals, 1),
        values,
    })
}
