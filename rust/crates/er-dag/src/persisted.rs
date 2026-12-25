use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::assembly::{Dag, Node};
use crate::builder::{NodeId, NodeKind};
use crate::policy::{ClassRule, NodePolicy, ResourceClass, TriggerRule};

/// The readiness topology recorded in one task row. Execution metadata that is
/// not a readiness input is deliberately absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedNode {
    pub task_id: String,
    pub seq: i64,
    pub kind: NodeKind,
    pub trigger_rule: TriggerRule,
    pub teardown: bool,
    pub upstream: Vec<String>,
    pub resource_class: Option<ResourceClass>,
    pub max_tries: i64,
}

/// Rebuild the accepted readiness graph without consulting the current build's
/// registry. `None` rejects a broken ledger instead of panicking in a sweep.
#[must_use]
pub fn assemble_persisted(
    name: String,
    structural_fingerprint: String,
    policy_hash: String,
    mut rows: Vec<PersistedNode>,
) -> Option<Dag> {
    if rows.is_empty() {
        return None;
    }
    rows.sort_by_key(|row| row.seq);
    let ids: BTreeMap<String, usize> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| (row.task_id.clone(), index))
        .collect();
    if ids.len() != rows.len() {
        return None;
    }
    let mut nodes = Vec::with_capacity(rows.len());
    for (index, row) in rows.into_iter().enumerate() {
        if usize::try_from(row.seq).ok()? != index {
            return None;
        }
        let upstream = row
            .upstream
            .iter()
            .map(|task_id| {
                let upstream = *ids.get(task_id)?;
                (upstream < index).then_some(NodeId {
                    index: upstream,
                    builder_id: 0,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let class = row
            .resource_class
            .map_or(ClassRule::FromRun, ClassRule::Fixed);
        nodes.push(Node {
            task_id: Cow::Owned(row.task_id),
            version: 0,
            kind: row.kind,
            input_names: Vec::new(),
            output_name: "",
            writes_lake: false,
            trigger_rule: row.trigger_rule,
            teardown: row.teardown,
            policy: NodePolicy {
                retries: u32::try_from(row.max_tries.saturating_sub(1)).ok()?,
                class,
                teardown: row.teardown,
                ..NodePolicy::default()
            },
            upstream,
        });
    }
    Some(Dag {
        name,
        nodes,
        structural_fingerprint,
        policy_hash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PassAction, TaskState, pass};

    fn row(task_id: &str, seq: i64, upstream: &[&str]) -> PersistedNode {
        PersistedNode {
            task_id: task_id.into(),
            seq,
            kind: NodeKind::Pod,
            trigger_rule: TriggerRule::AllSucceeded,
            teardown: false,
            upstream: upstream.iter().map(|id| (*id).into()).collect(),
            resource_class: Some(ResourceClass::M),
            max_tries: 3,
        }
    }

    #[test]
    fn reconstructs_the_accepted_topology() {
        let dag = assemble_persisted(
            "lake_maintain".into(),
            "fingerprint".into(),
            "policy".into(),
            vec![row("first", 0, &[]), row("second", 1, &["first"])],
        )
        .unwrap();
        assert_eq!(dag.nodes[1].task_id, "second");
        assert_eq!(dag.nodes[1].upstream[0].index(), 0);
        assert_eq!(
            pass(&dag, &[TaskState::Succeeded, TaskState::None]),
            vec![(1, PassAction::Schedule)]
        );
    }

    #[test]
    fn rejects_a_forward_dependency() {
        assert!(
            assemble_persisted(
                "broken".into(),
                String::new(),
                String::new(),
                vec![row("first", 0, &["second"]), row("second", 1, &[])],
            )
            .is_none()
        );
    }
}
