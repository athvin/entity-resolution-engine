//! Base-revision to head-revision schema compatibility.
//!
//! Live-store comparison treats an extra column as `Ahead`, because an old
//! binary must keep serving after an additive release rolls back. Revision
//! comparison has the opposite meaning: a base column missing from the head is
//! a removal and therefore breaking.

use std::collections::{BTreeMap, BTreeSet};

use er_entity_spec::{Catalog, Column, Entity, Store};

use crate::{DiffItem, Severity, missing_column_is_additive};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevisionDiff {
    pub changes: Vec<DiffItem>,
    pub version_errors: Vec<String>,
}

impl RevisionDiff {
    #[must_use]
    pub fn unapproved_breaking(&self, allowed: &BTreeSet<String>) -> Vec<&DiffItem> {
        self.changes
            .iter()
            .filter(|change| {
                change.severity == Severity::Breaking && !allowed.contains(&change.relation)
            })
            .collect()
    }

    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }
}

#[must_use]
pub fn diff_catalogs(base: &Catalog, head: &Catalog, store: Store) -> RevisionDiff {
    let mut out = RevisionDiff::default();
    let base_entities = entities_by_relation(base, store);
    let head_entities = entities_by_relation(head, store);
    let qualifier = store.qualifier();

    for (relation, head_entity) in &head_entities {
        let qualified_relation = format!("{qualifier}.{relation}");
        let before = out.changes.len();
        let Some(base_entity) = base_entities.get(relation) else {
            out.changes.push(DiffItem {
                relation: qualified_relation,
                severity: Severity::Safe,
                message: "relation was added".to_string(),
            });
            continue;
        };
        diff_entity(
            base_entity,
            head_entity,
            store,
            &qualified_relation,
            &mut out.changes,
        );
        let breaking = out.changes[before..]
            .iter()
            .any(|change| change.severity == Severity::Breaking);
        if breaking && head_entity.version <= base_entity.version {
            out.version_errors.push(format!(
                "{}: breaking change requires a version bump ({} -> {})",
                head_entity.name, base_entity.version, head_entity.version
            ));
        } else if !breaking && head_entity.version != base_entity.version {
            out.version_errors.push(format!(
                "{}: additive-only change must not bump version ({} -> {})",
                head_entity.name, base_entity.version, head_entity.version
            ));
        }
    }
    for relation in base_entities.keys() {
        if !head_entities.contains_key(relation) {
            out.changes.push(DiffItem {
                relation: format!("{qualifier}.{relation}"),
                severity: Severity::Breaking,
                message: "relation was removed".to_string(),
            });
        }
    }
    out
}

fn entities_by_relation(catalog: &Catalog, store: Store) -> BTreeMap<String, Entity> {
    catalog
        .for_store(store)
        .into_iter()
        .map(|entity| (entity.relation.clone(), entity.clone()))
        .collect()
}

fn diff_entity(
    base: &Entity,
    head: &Entity,
    store: Store,
    relation: &str,
    out: &mut Vec<DiffItem>,
) {
    let base_columns = columns_by_name(base);
    let head_columns = columns_by_name(head);
    for name in &head.deprecated_columns {
        if !base.deprecated_columns.contains(name) {
            out.push(DiffItem {
                relation: relation.to_string(),
                severity: Severity::Safe,
                message: format!("column {name} was deprecated"),
            });
        }
    }
    for name in &base.deprecated_columns {
        if !head.deprecated_columns.contains(name) && head_columns.contains_key(name.as_str()) {
            out.push(breaking(
                relation,
                format!("column {name} had its deprecation retracted"),
            ));
        }
    }
    for (name, head_column) in &head_columns {
        let Some(base_column) = base_columns.get(name) else {
            let severity = if missing_column_is_additive(store, head_column) {
                Severity::Safe
            } else {
                Severity::Breaking
            };
            out.push(DiffItem {
                relation: relation.to_string(),
                severity,
                message: format!("column {name} was added"),
            });
            continue;
        };
        if base_column.col_type != head_column.col_type {
            out.push(breaking(
                relation,
                format!(
                    "column {name}: type {:?} -> {:?}",
                    base_column.col_type, head_column.col_type
                ),
            ));
        }
        if base_column.nullable != head_column.nullable {
            out.push(breaking(
                relation,
                format!(
                    "column {name}: nullable {} -> {}",
                    base_column.nullable, head_column.nullable
                ),
            ));
        }
        if base_column.default != head_column.default {
            out.push(breaking(
                relation,
                format!("column {name}: default changed"),
            ));
        }
        if base_column.serial != head_column.serial {
            out.push(breaking(relation, format!("column {name}: serial changed")));
        }
        if base_column.references != head_column.references {
            let severity = if base_column.references.is_none() {
                Severity::Safe
            } else {
                Severity::Breaking
            };
            out.push(DiffItem {
                relation: relation.to_string(),
                severity,
                message: format!("column {name}: foreign key changed"),
            });
        }
        if base_column.accepted_values != head_column.accepted_values {
            out.push(breaking(
                relation,
                format!("column {name}: accepted values changed"),
            ));
        }
    }
    for name in base_columns.keys() {
        if !head_columns.contains_key(name) {
            if base
                .deprecated_columns
                .iter()
                .any(|deprecated| deprecated.as_str() == *name)
            {
                out.push(DiffItem {
                    relation: relation.to_string(),
                    severity: Severity::Safe,
                    message: format!("deprecated column {name} left the catalog"),
                });
            } else {
                out.push(breaking(relation, format!("column {name} was removed")));
            }
        }
    }
    if base.key != head.key {
        out.push(breaking(relation, "primary key changed".to_string()));
    }
    if base.natural_key != head.natural_key {
        out.push(breaking(relation, "natural key changed".to_string()));
    }
    if base.generate.history != head.generate.history {
        let severity = if head.generate.history {
            Severity::Safe
        } else {
            Severity::Breaking
        };
        out.push(DiffItem {
            relation: relation.to_string(),
            severity,
            message: "history generation changed".to_string(),
        });
    }

    let base_indexes: BTreeMap<_, _> = base
        .indexes
        .iter()
        .map(|index| (index.name.as_str(), index))
        .collect();
    let head_indexes: BTreeMap<_, _> = head
        .indexes
        .iter()
        .map(|index| (index.name.as_str(), index))
        .collect();
    for (name, head_index) in &head_indexes {
        match base_indexes.get(name) {
            None => out.push(DiffItem {
                relation: relation.to_string(),
                severity: Severity::Safe,
                message: format!("index {name} was added"),
            }),
            Some(base_index) if *base_index != *head_index => {
                out.push(breaking(relation, format!("index {name} changed in place")));
            }
            Some(_) => {}
        }
    }
    for name in base_indexes.keys() {
        if !head_indexes.contains_key(name) {
            out.push(breaking(relation, format!("index {name} was removed")));
        }
    }
}

fn columns_by_name(entity: &Entity) -> BTreeMap<&str, &Column> {
    entity
        .columns
        .iter()
        .map(|column| (column.name.as_str(), column))
        .collect()
}

fn breaking(relation: &str, message: String) -> DiffItem {
    DiffItem {
        relation: relation.to_string(),
        severity: Severity::Breaking,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity() -> Entity {
        serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/dataset/entity.yaml"
        )))
        .unwrap()
    }

    fn catalog(entity: &Entity) -> Catalog {
        Catalog::from_entities(vec![entity.clone()]).unwrap()
    }

    #[test]
    fn an_added_nullable_column_is_safe_without_a_version_bump() {
        let base = entity();
        let mut head = base.clone();
        head.columns.push(Column {
            name: "note".to_string(),
            col_type: er_entity_spec::ColumnType::Varchar,
            nullable: true,
            description: "A note.".to_string(),
            visibility: er_entity_spec::Visibility::Public,
            volatile: false,
            default: None,
            serial: false,
            references: None,
            accepted_values: None,
        });
        let diff = diff_catalogs(&catalog(&base), &catalog(&head), Store::Postgres);
        assert_eq!(diff.changes.len(), 1);
        assert_eq!(diff.changes[0].severity, Severity::Safe);
        assert_eq!(diff.version_errors, Vec::<String>::new());
        assert_eq!(
            diff.unapproved_breaking(&BTreeSet::new()),
            Vec::<&DiffItem>::new()
        );
    }

    #[test]
    fn a_removed_column_is_breaking_and_requires_a_version_bump() {
        let base = entity();
        let mut head = base.clone();
        head.columns.retain(|column| column.name != "display_name");
        let diff = diff_catalogs(&catalog(&base), &catalog(&head), Store::Postgres);
        assert_eq!(diff.changes[0].message, "column display_name was removed");
        assert_eq!(diff.version_errors.len(), 1);

        head.version += 1;
        let diff = diff_catalogs(&catalog(&base), &catalog(&head), Store::Postgres);
        assert_eq!(diff.version_errors, Vec::<String>::new());
        assert_eq!(diff.unapproved_breaking(&BTreeSet::new()).len(), 1);
        let allowed = BTreeSet::from(["public.datasets".to_string()]);
        assert_eq!(diff.unapproved_breaking(&allowed), Vec::<&DiffItem>::new());
    }

    #[test]
    fn additive_indexes_are_safe_but_in_place_changes_are_not() {
        let base = entity();
        let mut head = base.clone();
        head.indexes.push(er_entity_spec::Index {
            name: "datasets_display_name".to_string(),
            columns: vec!["display_name".to_string()],
            unique: false,
            r#where: None,
        });
        let diff = diff_catalogs(&catalog(&base), &catalog(&head), Store::Postgres);
        assert_eq!(diff.changes[0].severity, Severity::Safe);
        assert_eq!(diff.version_errors, Vec::<String>::new());

        head.indexes[0].columns.reverse();
        let diff = diff_catalogs(&catalog(&base), &catalog(&head), Store::Postgres);
        assert!(diff.changes.iter().any(|change| {
            change.severity == Severity::Breaking && change.message.contains("changed in place")
        }));
    }

    #[test]
    fn deprecation_is_a_two_release_removal_contract() {
        let base = entity();
        let mut deprecated = base.clone();
        deprecated
            .deprecated_columns
            .push("display_name".to_string());
        let diff = diff_catalogs(&catalog(&base), &catalog(&deprecated), Store::Postgres);
        assert!(diff.changes.iter().any(|change| {
            change.severity == Severity::Safe
                && change.message == "column display_name was deprecated"
        }));
        assert_eq!(diff.version_errors, Vec::<String>::new());

        let mut removed = deprecated.clone();
        removed
            .columns
            .retain(|column| column.name != "display_name");
        removed.deprecated_columns.clear();
        let diff = diff_catalogs(&catalog(&deprecated), &catalog(&removed), Store::Postgres);
        assert!(diff.changes.iter().any(|change| {
            change.severity == Severity::Safe
                && change.message == "deprecated column display_name left the catalog"
        }));
        assert_eq!(diff.version_errors, Vec::<String>::new());
        assert_eq!(
            diff.unapproved_breaking(&BTreeSet::new()),
            Vec::<&DiffItem>::new()
        );

        let diff = diff_catalogs(&catalog(&base), &catalog(&removed), Store::Postgres);
        assert!(diff.changes.iter().any(|change| {
            change.severity == Severity::Breaking
                && change.message == "column display_name was removed"
        }));
        assert_eq!(diff.version_errors.len(), 1);
    }
}
