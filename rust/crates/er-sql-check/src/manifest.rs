//! The canonical statement manifest consumed by real-database contract tests.
//!
//! It is emitted from the same statement model and SQL template transform as the
//! Rust query functions, so tests never need their own YAML parser or placeholder
//! rewriter.

use std::path::{Path, PathBuf};

use er_entity_spec::{Catalog, ColumnType, Store};
use serde::{Deserialize, Serialize};

use crate::emit::{normalized_sql, snapshot_substitution};
use crate::statement::{LoadedStatement, Returns};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementManifest {
    pub statements: Vec<ManifestStatement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestStatement {
    pub path: PathBuf,
    pub entity: String,
    pub operation: String,
    pub store: String,
    pub sql: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_param: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_marker: Option<String>,
    pub params: Vec<ManifestParam>,
    pub returns: Vec<ManifestReturnColumn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestParam {
    pub name: String,
    #[serde(rename = "type")]
    pub param_type: ColumnType,
    pub nullable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestReturnColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub col_type: ColumnType,
    pub nullable: bool,
}

#[must_use]
pub fn statement_manifest(
    statements: &[LoadedStatement],
    catalogs: &[&Catalog],
) -> StatementManifest {
    let statements = statements
        .iter()
        .map(|stmt| {
            let (store, entity) = catalogs
                .iter()
                .find_map(|catalog| {
                    let entity = catalog.by_name(&stmt.entity)?;
                    let store = if entity.has_store(Store::Duckdb) {
                        Store::Duckdb
                    } else {
                        Store::Postgres
                    };
                    Some((store, entity))
                })
                .unwrap_or_else(|| panic!("statement entity {} is not in a catalog", stmt.entity));
            let returns = match &stmt.returns {
                Returns::Entity => entity
                    .columns
                    .iter()
                    .map(|column| ManifestReturnColumn {
                        name: column.name.clone(),
                        col_type: column.col_type,
                        nullable: column.nullable,
                    })
                    .collect(),
                Returns::Columns(columns) => columns
                    .iter()
                    .map(|column| ManifestReturnColumn {
                        name: column.name.clone(),
                        col_type: column.col_type,
                        nullable: column.nullable,
                    })
                    .collect(),
                Returns::None => Vec::new(),
            };
            let substitution = snapshot_substitution(stmt);
            ManifestStatement {
                path: repo_relative(&stmt.path),
                entity: stmt.entity.clone(),
                operation: stmt.operation.folder().to_string(),
                store: store.qualifier().to_string(),
                sql: normalized_sql(stmt, store),
                snapshot_param: substitution.as_ref().map(|s| s.0.clone()),
                snapshot_marker: substitution.map(|s| s.1),
                params: stmt
                    .params
                    .iter()
                    .map(|param| ManifestParam {
                        name: param.name.clone(),
                        param_type: param.param_type,
                        nullable: param.nullable,
                    })
                    .collect(),
                returns,
            }
        })
        .collect();
    StatementManifest { statements }
}

#[must_use]
pub fn emit_statement_manifest(statements: &[LoadedStatement], catalogs: &[&Catalog]) -> String {
    let mut json = serde_json::to_string_pretty(&statement_manifest(statements, catalogs))
        .expect("the statement manifest serializes");
    json.push('\n');
    json
}

fn repo_relative(path: &Path) -> PathBuf {
    let components: Vec<_> = path.components().collect();
    let start = components
        .iter()
        .position(|component| component.as_os_str() == "entities")
        .unwrap_or(0);
    components[start..].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Operation, load_statements};

    #[test]
    fn the_manifest_uses_repo_paths_and_the_emitters_positional_sql() {
        let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities"));
        let catalog = Catalog::load_dir(&dir).unwrap();
        let statements = load_statements(&dir, &catalog).unwrap();
        let manifest = statement_manifest(&statements, &[&catalog]);
        let dataset = manifest
            .statements
            .iter()
            .find(|stmt| {
                stmt.entity == "dataset"
                    && stmt.operation == "read"
                    && stmt.sql.contains("WHERE id = $1")
            })
            .expect("dataset by_id");
        assert_eq!(dataset.path, Path::new("entities/dataset/read/by_id.sql"));
        assert!(dataset.sql.starts_with("SELECT\n"));
        assert_eq!(dataset.params[0].name, "id");
        assert!(
            manifest
                .statements
                .iter()
                .all(|stmt| !stmt.path.is_absolute())
        );
        assert!(
            manifest
                .statements
                .iter()
                .any(|stmt| stmt.operation == Operation::Create.folder())
        );
        let pinned = manifest
            .statements
            .iter()
            .find(|stmt| stmt.snapshot_param.is_some())
            .expect("a pinned lake read");
        assert_eq!(pinned.snapshot_marker.as_deref(), Some("{snapshot}"));
        assert!(pinned.sql.contains("AT (VERSION => {snapshot})"));
    }
}
