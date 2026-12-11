//! Resolve the selected golden records to one bounded manual merge plan.

use std::collections::BTreeSet;

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::MAX_MERGE_MEMBERS;
use crate::web_session::Refusal;

#[derive(Deserialize)]
pub(super) struct Selection {
    pub(super) entities: Vec<String>,
    pub(super) survivor: String,
}

#[derive(Serialize)]
pub(super) struct Preview {
    pub(super) version: String,
    pub(super) records: usize,
    pub(super) sides: Vec<MergeSide>,
}

#[derive(Serialize)]
pub(super) struct MergeSide {
    entity_id: String,
    records: usize,
}

pub(super) struct Plan {
    pub(super) preview: Preview,
    pub(super) master: String,
    pub(super) records: BTreeSet<String>,
}

pub(super) fn validate(selection: &Selection) -> Result<(), Refusal> {
    let distinct: BTreeSet<_> = selection.entities.iter().collect();
    if !(2..=MAX_MERGE_MEMBERS).contains(&distinct.len())
        || distinct.len() != selection.entities.len()
        || selection.entities.iter().any(String::is_empty)
        || !distinct.contains(&selection.survivor)
    {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "choose 2 to 50 different entities and one survivor from the selection".into(),
        ));
    }
    Ok(())
}

pub(super) fn at_snapshot(
    lake: &duckdb::Connection,
    dataset_id: &str,
    snapshot: i64,
    selection: &Selection,
    protected: &[String],
) -> Result<Plan, Refusal> {
    let mut master = None;
    let mut survivor_members = BTreeSet::new();
    let mut records = BTreeSet::new();
    let mut sides = Vec::with_capacity(selection.entities.len());
    for entity_id in &selection.entities {
        let excess = MAX_MERGE_MEMBERS + 1 - records.len();
        let limit = i64::try_from(excess).expect("the member limit fits in i64");
        let members = er_entities::entity_membership::read::manual_merge_member_keys(
            lake, snapshot, entity_id, limit,
        )
        .map_err(|error| {
            tracing::warn!("could not read manual merge membership: {error}");
            Refusal(
                StatusCode::SERVICE_UNAVAILABLE,
                "lake_unavailable",
                "could not review the selected members".into(),
            )
        })?;
        let first = members.first().ok_or_else(|| {
            Refusal(
                StatusCode::NOT_FOUND,
                "not_found",
                "a selected entity no longer has member records".into(),
            )
        })?;
        if entity_id == &selection.survivor {
            master = Some(first.record_key.clone());
            survivor_members.extend(members.iter().map(|row| row.record_key.clone()));
        }
        sides.push(MergeSide {
            entity_id: entity_id.clone(),
            records: members.len(),
        });
        records.extend(members.into_iter().map(|row| row.record_key));
        if records.len() > MAX_MERGE_MEMBERS {
            return Err(Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "a merge takes at most 50 member records".into(),
            ));
        }
    }
    let mut master = master.ok_or_else(|| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "choose which entity survives".into(),
        )
    })?;
    let mut protected_members = protected.iter().filter(|key| records.contains(*key));
    if let Some(protected_master) = protected_members.next() {
        if !survivor_members.contains(protected_master) || protected_members.next().is_some() {
            return Err(Refusal(
                StatusCode::CONFLICT,
                "conflict",
                "a protected record can only join the merge as the master".into(),
            ));
        }
        master.clone_from(protected_master);
    }
    let version = crate::pg::hash_secret(
        &json!([dataset_id, snapshot, selection.entities, master, records]).to_string(),
    );
    Ok(Plan {
        preview: Preview {
            version,
            records: records.len(),
            sides,
        },
        master,
        records,
    })
}
