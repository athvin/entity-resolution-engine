//! Survivorship preview (#1616): what a DRAFT config's golden-record rules
//! would do to real golden records, before anything is published.
//!
//! The only way to see a survivorship change used to be to publish it and wait
//! for the rebuild. This runs the golden stage's own generators —
//! [`er_golden::golden_lineage_sql`] and [`er_golden::golden_records_sql`], or
//! their account twins — twice over a small sample of entities: once under the
//! active config and once under the draft, from the same snapshot of the
//! standardized records and the same entity membership. So the "proposed"
//! column is not an approximation of the golden stage; it is the golden stage,
//! restricted to the sampled entities. Survivorship is decided per entity
//! (every window partitions by `entity_id`), which is what makes restricting
//! the input sound: an entity's golden record depends on its own members and
//! nothing else.
//!
//! Two things a run does that this deliberately leaves out, both applied AFTER
//! survivorship and both independent of the rules being previewed: steward
//! field overrides (mass update, the merge dialog's per-record pins) and the
//! publish itself. A field a steward has pinned keeps its pin whatever the
//! rules say.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use dedupe_core::session::Session;
use er_config::Config;

/// The most entities one preview assembles. A preview is two golden assemblies
/// over the sample, run on a request path; fifty is enough to see a rule's
/// effect and small enough to answer while someone is editing.
pub const MAX_SAMPLE: usize = 50;

/// One golden column of one entity, under both configs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewField {
    /// The golden-record column.
    pub column: String,
    /// The survivorship token that decides it under the DRAFT (`address`
    /// decides every `addr_*` column at once).
    pub attribute: String,
    pub current_value: Option<String>,
    pub proposed_value: Option<String>,
    /// The source system of the member record whose value survived.
    pub current_source: Option<String>,
    pub proposed_source: Option<String>,
    /// The rule that decided it, or `tiebreak_deterministic`.
    pub current_rule: Option<String>,
    pub proposed_rule: Option<String>,
}

impl PreviewField {
    /// Whether the golden VALUE changes. A different winning source with the
    /// same value is not a change to the golden record.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.current_value != self.proposed_value
    }
}

/// One sampled entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewEntity {
    pub entity_id: String,
    /// Member records the survivorship chose among.
    pub members: i64,
    pub fields: Vec<PreviewField>,
}

impl PreviewEntity {
    #[must_use]
    pub fn changed(&self) -> bool {
        self.fields.iter().any(PreviewField::changed)
    }
}

/// What a draft would do to a sample of golden records.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SurvivorshipPreview {
    /// The lake snapshot both assemblies read.
    pub snapshot: i64,
    pub entities: Vec<PreviewEntity>,
}

/// The relation names one assembly reads, by entity type.
fn std_relation(account: bool) -> &'static str {
    if account {
        "acct_int_std_records"
    } else {
        "int_std_records"
    }
}

fn lit(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Golden column -> the survivorship token that decides it, in output order.
fn column_tokens(config: &Config, account: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = er_golden::lineage::resolved_scalars(config, account)
        .into_iter()
        .map(|a| (a.to_string(), a.to_string()))
        .collect();
    for group in er_golden::lineage::resolved_groups(config, account) {
        for field in group.fields {
            out.push((field.to_string(), group.token.to_string()));
        }
    }
    out
}

/// The SQL for one config's golden assembly over the sampled relations.
///
/// # Errors
/// A survivorship chain the generator refuses — an unknown rule, a missing
/// chain, a synthesizing rule mixed with ranking ones.
pub fn assembly_sql(config: &Config, account: bool, run_at: &str) -> Result<(String, String)> {
    let (lineage, records) = if account {
        (
            er_golden::acct_golden_lineage_sql(
                config,
                "__sp_std",
                "__sp_members",
                "__sp_entities",
                run_at,
            )?,
            er_golden::acct_golden_records_sql(
                config,
                "__sp_lineage",
                "__sp_std",
                "__sp_members",
                "__sp_entities",
                run_at,
            ),
        )
    } else {
        (
            er_golden::golden_lineage_sql(
                config,
                "__sp_std",
                "__sp_members",
                "__sp_entities",
                run_at,
            )?,
            er_golden::golden_records_sql(
                config,
                "__sp_lineage",
                "__sp_std",
                "__sp_members",
                "__sp_entities",
                run_at,
            ),
        )
    };
    Ok((lineage, records))
}

/// Values per (entity, column) and decisions per (entity, token).
struct Assembly {
    values: BTreeMap<(String, String), Option<String>>,
    decisions: BTreeMap<(String, String), (Option<String>, Option<String>)>,
}

fn assemble(
    session: &Session,
    config: &Config,
    account: bool,
    columns: &[String],
    run_at: &str,
) -> Result<Assembly> {
    let (lineage, records) = assembly_sql(config, account, run_at)?;
    session.execute_batch(&format!(
        "drop table if exists __sp_lineage; create temp table __sp_lineage as {lineage}"
    ))?;
    session.execute_batch(&format!(
        "drop table if exists __sp_records; create temp table __sp_records as {records}"
    ))?;
    let present: BTreeSet<String> = session
        .query_scratch_strings(
            "select column_name from duckdb_columns() \
             where database_name = 'temp' and table_name = '__sp_records'",
        )?
        .into_iter()
        .filter_map(|r| r.into_iter().next())
        .collect();
    let mut values = BTreeMap::new();
    let wanted: Vec<&String> = columns.iter().filter(|c| present.contains(*c)).collect();
    if !wanted.is_empty() {
        let object = wanted
            .iter()
            .map(|c| {
                format!(
                    "{}, cast(\"{}\" as varchar)",
                    lit(c),
                    c.replace('"', "\"\"")
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        for row in session.query_scratch_strings(&format!(
            "select id, cast(json_object({object}) as varchar) from __sp_records"
        ))? {
            let (Some(id), Some(json)) = (row.first(), row.get(1)) else {
                continue;
            };
            let parsed: serde_json::Value =
                serde_json::from_str(json).context("reading a previewed golden record")?;
            for column in &wanted {
                let value = parsed
                    .get(column.as_str())
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
                values.insert((id.clone(), (*column).clone()), value);
            }
        }
    }
    let mut decisions = BTreeMap::new();
    for row in session.query_scratch_strings(
        "select cast(json_object('e', entity_id, 'a', attribute, 's', source_system, \
         'r', rule) as varchar) from __sp_lineage",
    )? {
        let Some(json) = row.first() else { continue };
        let parsed: serde_json::Value =
            serde_json::from_str(json).context("reading a previewed lineage row")?;
        let text = |k: &str| {
            parsed
                .get(k)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        if let (Some(entity), Some(attribute)) = (text("e"), text("a")) {
            decisions.insert((entity, attribute), (text("s"), text("r")));
        }
    }
    Ok(Assembly { values, decisions })
}

/// Preview `draft` against `current` over a sample of `entity_ids`, or over
/// `sample` multi-record entities chosen deterministically when none are named.
///
/// An empty preview — no entities — when the lake has not resolved anything
/// yet, which is the honest answer rather than an error.
///
/// # Errors
/// A chain the generator refuses (see [`assembly_sql`]), or a lake read.
pub fn preview_survivorship(
    session: &Session,
    snapshot: i64,
    current: &Config,
    draft: &Config,
    entity_ids: &[String],
    sample: usize,
) -> Result<SurvivorshipPreview> {
    let account = !draft.entity_type.is_person();
    let std_rel = std_relation(account);
    let run_at = "1970-01-01 00:00:00";
    // Refuse a bad chain before reading anything.
    assembly_sql(draft, account, run_at)?;
    assembly_sql(current, account, run_at)?;
    for relation in [std_rel, "entity_membership", "entities"] {
        if !session.lake_table_exists(relation)? {
            return Ok(SurvivorshipPreview {
                snapshot,
                entities: Vec::new(),
            });
        }
    }
    let std = session.register_lake_table_at_version(std_rel, "__sp_std_all", snapshot)?;
    let members =
        session.register_lake_table_at_version("entity_membership", "__sp_mem_all", snapshot)?;
    let entities = session.register_lake_table_at_version("entities", "__sp_ent_all", snapshot)?;

    let limit = sample.clamp(1, MAX_SAMPLE);
    let chosen = if entity_ids.is_empty() {
        // Multi-record entities only: a lone record wins every field under any
        // rule, so sampling one would spend the preview on rows that cannot
        // change. `md5` spreads the choice across the corpus while staying the
        // same choice for the same snapshot, so an edit compares like with like.
        format!(
            "select m.entity_id from {mem} as m \
             join {ent} as e on e.id = m.entity_id and e.status = 'active' \
             group by m.entity_id having count(*) > 1 \
             order by md5(m.entity_id) limit {limit}",
            mem = members.physical,
            ent = entities.physical,
        )
    } else {
        let ids = entity_ids
            .iter()
            .take(MAX_SAMPLE)
            .map(|id| lit(id))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "select e.id as entity_id from {ent} as e \
             where e.status = 'active' and e.id in ({ids})",
            ent = entities.physical,
        )
    };
    session.execute_batch(&format!(
        "drop table if exists __sp_ids; create temp table __sp_ids as {chosen};
         drop table if exists __sp_members; create temp table __sp_members as
             select m.* from {mem} as m where m.entity_id in (select entity_id from __sp_ids);
         drop table if exists __sp_entities; create temp table __sp_entities as
             select e.* from {ent} as e where e.id in (select entity_id from __sp_ids);
         drop table if exists __sp_std; create temp table __sp_std as
             select r.* from {std} as r
             where r.record_key in (select record_key from __sp_members);",
        mem = members.physical,
        ent = entities.physical,
        std = std.physical,
    ))?;

    let current_columns = column_tokens(current, account);
    let draft_columns = column_tokens(draft, account);
    let mut columns: Vec<String> = draft_columns.iter().map(|(c, _)| c.clone()).collect();
    for (c, _) in &current_columns {
        if !columns.contains(c) {
            columns.push(c.clone());
        }
    }
    let token = |set: &[(String, String)], column: &str| {
        set.iter()
            .find(|(c, _)| c == column)
            .map(|(_, t)| t.clone())
    };

    let before = assemble(session, current, account, &columns, run_at)?;
    let after = assemble(session, draft, account, &columns, run_at)?;

    let mut out = Vec::new();
    for row in session.query_scratch_strings(
        "select entity_id, count(*) from __sp_members group by entity_id order by entity_id",
    )? {
        let (Some(entity_id), Some(count)) = (row.first(), row.get(1)) else {
            continue;
        };
        let mut fields = Vec::new();
        for column in &columns {
            let key = (entity_id.clone(), column.clone());
            let decision = |assembly: &Assembly, set: &[(String, String)]| {
                token(set, column)
                    .and_then(|t| assembly.decisions.get(&(entity_id.clone(), t)).cloned())
                    .unwrap_or((None, None))
            };
            let (current_source, current_rule) = decision(&before, &current_columns);
            let (proposed_source, proposed_rule) = decision(&after, &draft_columns);
            fields.push(PreviewField {
                column: column.clone(),
                attribute: token(&draft_columns, column)
                    .or_else(|| token(&current_columns, column))
                    .unwrap_or_else(|| column.clone()),
                current_value: before.values.get(&key).cloned().flatten(),
                proposed_value: after.values.get(&key).cloned().flatten(),
                current_source,
                proposed_source,
                current_rule,
                proposed_rule,
            });
        }
        out.push(PreviewEntity {
            entity_id: entity_id.clone(),
            members: count.parse().unwrap_or(0),
            fields,
        });
    }
    Ok(SurvivorshipPreview {
        snapshot,
        entities: out,
    })
}
