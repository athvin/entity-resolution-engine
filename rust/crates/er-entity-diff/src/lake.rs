//! Reading the live DuckLake schema into [`LiveColumn`] values. DuckLake exposes
//! the attached catalog through DuckDB's `information_schema`; the reported types
//! are normalised to the entity vocabulary's spelling (`VARCHAR[]` ->
//! `LIST(VARCHAR)`).

use std::collections::BTreeMap;

use crate::{LiveColumn, normalize_default};

/// Attach a DuckLake catalog as `lake` on a bare DuckDB connection, the way the
/// engine's `Session::attach_ducklake` does (format pinned: no automatic
/// catalog migration behind our back; no catalog-inlined small writes). For the
/// CLI's `--store duckdb`, which has no engine session; the server and the
/// dispatcher reconcile through the session they already hold.
///
/// Honours `ER_DUCKDB_EXTENSION_DIR` the same way `SessionOptions::with_baked_extensions`
/// does, so this path does not reach the DuckDB extension repository inside a
/// container either. Keeping the two in step is the whole reason this duplication
/// is called out above rather than left to be discovered.
///
/// `metadata_schema` is DuckLake's `METADATA_SCHEMA` attach option — the
/// schema inside a shared Postgres metadata database holding this lake's own
/// catalog tables (how several datasets share one tenant database as disjoint
/// lakes). `None` omits it; file catalogs take no such option.
///
/// # Errors
/// Propagates the extension load or the ATTACH error.
pub fn attach_lake(
    conn: &duckdb::Connection,
    metadata: &str,
    data_path: Option<&str>,
    metadata_schema: Option<&str>,
    read_only: bool,
) -> duckdb::Result<()> {
    let baked = std::env::var("ER_DUCKDB_EXTENSION_DIR")
        .ok()
        .filter(|d| !d.is_empty());
    if let Some(dir) = &baked {
        conn.execute_batch(&format!(
            "SET extension_directory = '{}';\nSET autoinstall_known_extensions = false;",
            dir.replace('\'', "''")
        ))?;
    } else {
        conn.execute_batch("INSTALL ducklake;")?;
    }
    conn.execute_batch("LOAD ducklake;")?;
    let mut options = Vec::new();
    if let Some(dp) = data_path {
        options.push(format!("DATA_PATH '{}'", dp.replace('\'', "''")));
    }
    if let Some(ms) = metadata_schema {
        options.push(format!("METADATA_SCHEMA '{}'", ms.replace('\'', "''")));
    }
    if read_only {
        options.push("READ_ONLY".to_string());
    }
    options.push("AUTOMATIC_MIGRATION false".to_string());
    conn.execute_batch(&format!(
        "ATTACH 'ducklake:{}' AS lake ({});",
        metadata.replace('\'', "''"),
        options.join(", ")
    ))?;
    if !read_only {
        conn.execute_batch("CALL lake.set_option('data_inlining_row_limit', 0);")?;
    }
    Ok(())
}

/// Read the `lake.main.*` columns, in ordinal order, keyed by bare relation name,
/// restricted to `relations`.
///
/// # Errors
/// Propagates the DuckDB query error.
pub fn read_lake_columns(
    conn: &duckdb::Connection,
    relations: &[String],
) -> duckdb::Result<BTreeMap<String, Vec<LiveColumn>>> {
    let wanted: std::collections::BTreeSet<&str> = relations.iter().map(String::as_str).collect();
    let mut stmt = conn.prepare(
        "SELECT table_name, column_name, data_type, is_nullable, column_default \
         FROM information_schema.columns \
         WHERE table_catalog = 'lake' AND table_schema = 'main' \
         ORDER BY table_name, ordinal_position",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
        ))
    })?;

    let mut out: BTreeMap<String, Vec<LiveColumn>> = BTreeMap::new();
    for row in rows {
        let (table, name, data_type, is_nullable, default) = row?;
        let default = default.map(|expression| normalize_default(&expression));
        if !wanted.contains(table.as_str()) {
            continue;
        }
        out.entry(table).or_default().push(LiveColumn {
            name,
            type_name: normalize_lake_type(&data_type),
            nullable: is_nullable == "YES",
            default,
        });
    }
    Ok(out)
}

/// Map a DuckDB `information_schema.data_type` to the entity vocabulary's DuckLake
/// spelling (what `ColumnType::ducklake_type` returns).
fn normalize_lake_type(data_type: &str) -> String {
    match data_type {
        "VARCHAR[]" => "LIST(VARCHAR)".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff_store;
    use er_entity_spec::{Catalog, Entity, Store};

    const GOLDEN_YAML: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../entities/golden_record/entity.yaml"
    ));

    #[test]
    fn lake_schema_built_from_generated_ddl_has_no_diff() {
        let entity: Entity = serde_norway::from_str(GOLDEN_YAML).unwrap();
        let catalog = Catalog::from_entities(vec![entity.clone()]).unwrap();

        let conn = duckdb::Connection::open_in_memory().unwrap();
        // JSON is DuckDB's bundled type (the metadata column); attach a plain
        // in-memory catalog named `lake` with its default `main` schema.
        let _ = conn.execute_batch("INSTALL json; LOAD json;");
        conn.execute_batch("ATTACH ':memory:' AS lake;").unwrap();
        let ddl = er_entity_gen::emit_lake_ddl(&entity).unwrap();
        conn.execute_batch(&ddl).unwrap();

        let live = read_lake_columns(&conn, &["golden_records".to_string()]).unwrap();
        assert_eq!(live.get("golden_records").map(Vec::len), Some(17));
        assert_eq!(diff_store(&catalog, Store::Duckdb, &live), Vec::new());
    }
}
