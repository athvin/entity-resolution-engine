//! The statistics a survivorship suggestion is made from (#1617).
//!
//! For each golden attribute the config elects — the scalar ones and each
//! survivorship group, exactly as the golden stage resolves them — and for
//! each source, at one snapshot:
//!
//! * how many of the source's member records carry the attribute, and how many
//!   of those the standardizer marked valid (where the attribute has a flag);
//! * on how many entities the source and another source both carry it, and on
//!   how many of those the source's value equals another source's — its
//!   AGREEMENT;
//!
//! and per attribute, on how many entities the sources carry two or more
//! different values, and how often the most recent record carries the value
//! most sources agree on — whether `recency` would pick the agreed value.
//!
//! Values never leave SQL: every query returns counts. Every read is a scratch
//! query over a snapshot-pinned temp view, the shape `grain.rs` and the
//! survivorship preview use, because the relation (person or account) and the
//! attribute expressions (a group concatenates its fields) depend on the
//! config.

use anyhow::{Context, Result};
use dedupe_core::session::Session;
use er_config::Config;

/// One source's counts for one attribute.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceAttributeCounts {
    /// The survivorship token (`email`, `address`, a group's token).
    pub attribute: String,
    pub source: String,
    /// Member records of the source.
    pub records: i64,
    /// Of those, records carrying the attribute.
    pub filled: i64,
    /// Of those, values marked valid; `None` for an attribute with no flag.
    pub valid: Option<i64>,
    /// Entities where this source and another both carry the attribute.
    pub shared_entities: i64,
    /// Of those, entities where this source's value equals another source's.
    pub agreeing_entities: i64,
}

/// One attribute's disagreement counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttributeContestCounts {
    pub attribute: String,
    /// Entities whose records carry two or more different values.
    pub contested_entities: i64,
    /// Of those, entities where one value is held by more sources than any
    /// other — a majority there is to agree with.
    pub with_majority: i64,
    /// Of those, entities whose most recent record carries the majority value.
    pub newest_is_majority: i64,
}

/// Everything a suggestion is made from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SurvivorshipStats {
    pub snapshot: i64,
    pub per_source: Vec<SourceAttributeCounts>,
    pub contests: Vec<AttributeContestCounts>,
}

/// How one golden attribute is read off a standardized record.
struct AttributeRead {
    token: String,
    /// The value expression over the standardized relation `s`.
    value: String,
    /// The validity flag over `s`, for an attribute with one.
    valid: Option<&'static str>,
}

fn validity(attribute: &str, account: bool) -> Option<&'static str> {
    match attribute {
        "email" if !account => Some("s.email_valid"),
        "phone_e164" => Some("s.phone_valid"),
        _ => None,
    }
}

/// The attributes the golden stage elects for `config`, as the stage resolves
/// them: each independent scalar, then each group — its controlling field, or
/// every field joined by `chr(31)`, which is what the chain ranks on.
fn attribute_reads(config: &Config, account: bool) -> Vec<AttributeRead> {
    let mut reads: Vec<AttributeRead> = er_golden::lineage::resolved_scalars(config, account)
        .into_iter()
        .map(|attribute| AttributeRead {
            token: attribute.to_string(),
            value: format!("cast(s.{attribute} as varchar)"),
            valid: validity(attribute, account),
        })
        .collect();
    for group in er_golden::lineage::resolved_groups(config, account) {
        let value = group.controlling.map_or_else(
            || {
                let parts = group
                    .fields
                    .iter()
                    .map(|f| format!("coalesce(cast(s.{f} as varchar), '')"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "nullif(concat_ws(chr(31), {parts}), repeat(chr(31), {}))",
                    group.fields.len().saturating_sub(1)
                )
            },
            |field| format!("cast(s.{field} as varchar)"),
        );
        reads.push(AttributeRead {
            token: group.token.to_string(),
            value,
            valid: None,
        });
    }
    reads
}

fn int(row: &[String], index: usize) -> i64 {
    row.get(index).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// Measure `config`'s golden attributes at `snapshot`. `None` when the dataset
/// has not resolved anything yet: no standardized records or no membership.
///
/// # Errors
/// Propagates the lake reads.
pub fn survivorship_stats(
    session: &Session,
    snapshot: i64,
    config: &Config,
    account: bool,
) -> Result<Option<SurvivorshipStats>> {
    let std_relation = if account {
        "acct_int_std_records"
    } else {
        "int_std_records"
    };
    for relation in [std_relation, "entity_membership"] {
        if !session
            .lake_table_exists(relation)
            .with_context(|| format!("checking for {relation}"))?
        {
            return Ok(None);
        }
    }
    let std = session
        .register_lake_table_at_version(std_relation, "__surv_std", snapshot)
        .with_context(|| format!("opening {std_relation} at snapshot {snapshot}"))?;
    let membership = session
        .register_lake_table_at_version("entity_membership", "__surv_mem", snapshot)
        .with_context(|| format!("opening entity_membership at snapshot {snapshot}"))?;

    let mut out = SurvivorshipStats {
        snapshot,
        ..SurvivorshipStats::default()
    };
    for read in attribute_reads(config, account) {
        let valid = read.valid.unwrap_or("cast(null as boolean)");
        // One member record per row: its entity, source, value (trimmed,
        // blank as null — the golden stage elects no blank), validity and the
        // time `recency` orders by.
        let members = format!(
            "select m.entity_id, s.source_system as src, s.record_key as rk,
                    nullif(trim({value}), '') as v, {valid} as ok,
                    coalesce(s.updated_at_source, s.ingested_at) as t
             from {std} s join {mem} m on m.record_key = s.record_key",
            value = read.value,
            std = std.physical,
            mem = membership.physical,
        );
        let per_source = session.query_scratch_strings(&format!(
            "with m as ({members}),
             per_src as (
                 select src, count(*) as records, count(v) as filled,
                        cast(sum(case when v is not null and ok then 1 else 0 end) as bigint) as valid_n
                 from m group by src
             ),
             sv as (select distinct entity_id, src, v from m where v is not null),
             pairs as (
                 select a.entity_id, a.src, max(case when a.v = b.v then 1 else 0 end) as agrees
                 from sv a join sv b on a.entity_id = b.entity_id and a.src <> b.src
                 group by a.entity_id, a.src
             ),
             agree as (
                 select src, count(*) as shared, cast(sum(agrees) as bigint) as agreeing
                 from pairs group by src
             )
             select p.src, p.records, p.filled, p.valid_n,
                    coalesce(a.shared, 0), coalesce(a.agreeing, 0)
             from per_src p left join agree a on a.src = p.src
             order by p.src"
        ))?;
        for row in &per_source {
            out.per_source.push(SourceAttributeCounts {
                attribute: read.token.clone(),
                source: row.first().cloned().unwrap_or_default(),
                records: int(row, 1),
                filled: int(row, 2),
                valid: read.valid.map(|_| int(row, 3)),
                shared_entities: int(row, 4),
                agreeing_entities: int(row, 5),
            });
        }
        // A majority is the value held by more SOURCES than any other — not
        // more records, or one source delivering a value twice would outvote
        // two sources that agree.
        let contest = session.query_scratch_strings(&format!(
            "with m as ({members}),
             sv as (
                 select entity_id, v, count(distinct src) as nsrc
                 from m where v is not null group by entity_id, v
             ),
             ent as (
                 select entity_id, max(nsrc) as top from sv
                 group by entity_id having count(*) >= 2
             ),
             maj as (
                 select s.entity_id, min(s.v) as v
                 from sv s join ent e on e.entity_id = s.entity_id and s.nsrc = e.top
                 group by s.entity_id having count(*) = 1
             ),
             newest as (
                 select entity_id, v from (
                     select entity_id, v,
                            row_number() over (
                                partition by entity_id order by t desc nulls last, rk asc
                            ) as n
                     from m where v is not null
                 ) where n = 1
             )
             select (select count(*) from ent),
                    (select count(*) from maj),
                    (select count(*) from maj j join newest w
                        on w.entity_id = j.entity_id and w.v = j.v)"
        ))?;
        let row = contest.first().cloned().unwrap_or_default();
        out.contests.push(AttributeContestCounts {
            attribute: read.token,
            contested_entities: int(&row, 0),
            with_majority: int(&row, 1),
            newest_is_majority: int(&row, 2),
        });
    }
    Ok(Some(out))
}
