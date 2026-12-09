//! Real-DuckDB contracts over the generated statement manifest.
//!
//! Reads compare `DESCRIBE` with the declared result shape. Writes execute once
//! against tables built from generated DDL and roll back, covering statements
//! DataFusion cannot plan without duplicating the emitter's SQL rewrite here.

use std::path::PathBuf;

use er_entity_spec::{Catalog, ColumnType, Store};
use er_sql_check::{ManifestParam, ManifestStatement, StatementManifest, rewrite_lake};
use regex::{NoExpand, Regex};

fn entities_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities"))
}

fn manifest() -> StatementManifest {
    serde_json::from_str(include_str!("../../er-entities/statement_manifest.json"))
        .expect("the generated statement manifest parses")
}

fn substitute_params(
    sql: &str,
    stmt: &ManifestStatement,
    value: &dyn Fn(&ManifestParam) -> String,
) -> String {
    // DESCRIBE cannot type DuckLake's splice marker. Turn it back into a named
    // parameter, then apply the same lake-pin removal as the analyser.
    let sql = stmt.sql.replace("{snapshot}", "$snapshot");
    let rewritten = rewrite_lake(&sql);
    let mut out = rewritten.sql;
    for param in &stmt.params {
        let re = Regex::new(&format!(r"\${}\b", regex::escape(&param.name))).unwrap();
        out = re.replace_all(&out, NoExpand(&value(param))).to_string();
    }
    out
}

fn null_literal(param: &ManifestParam) -> String {
    format!("NULL::{}", param.param_type.ducklake_type())
}

fn sample_literal(param: &ManifestParam) -> String {
    match param.param_type {
        ColumnType::Varchar => "'er_oracle'".to_string(),
        ColumnType::Bigint => "1".to_string(),
        ColumnType::Double => "1.0".to_string(),
        ColumnType::Boolean => "TRUE".to_string(),
        ColumnType::Date => "DATE '2024-01-01'".to_string(),
        ColumnType::Timestamp => "TIMESTAMP '2024-01-01 00:00:00'".to_string(),
        ColumnType::Json => "'{}'::JSON".to_string(),
        ColumnType::ListVarchar => "['er_oracle']::VARCHAR[]".to_string(),
    }
}

fn lake_connection(catalog: &Catalog) -> duckdb::Connection {
    let conn = duckdb::Connection::open_in_memory().expect("open duckdb");
    let _ = conn.execute_batch("INSTALL json; LOAD json;");
    // A plain in-memory catalog needs no DuckLake extension. Every table comes
    // from the generated DDL, including relations read by other entities.
    conn.execute_batch("ATTACH ':memory:' AS lake;")
        .expect("attach lake");
    for entity in catalog.for_store(Store::Duckdb) {
        let ddl = er_entity_gen::emit_lake_ddl(entity).expect("lake DDL");
        conn.execute_batch(&ddl)
            .unwrap_or_else(|error| panic!("create {}: {error}", entity.relation));
    }
    conn
}

#[test]
fn oracle_lake_reads_match_their_declared_shape() {
    let catalog = Catalog::load_dir(entities_dir()).expect("entities load");
    let manifest = manifest();
    let conn = lake_connection(&catalog);
    let mut described = 0usize;

    for stmt in manifest
        .statements
        .iter()
        .filter(|stmt| stmt.store == "lake" && stmt.operation == "read")
    {
        let expected: Vec<(String, String)> = stmt
            .returns
            .iter()
            .map(|column| {
                (
                    column.name.clone(),
                    column.col_type.ducklake_type().to_string(),
                )
            })
            .collect();
        let described_sql = substitute_params(&stmt.sql, stmt, &null_literal);
        let mut prepared = conn
            .prepare(&format!("DESCRIBE {described_sql}"))
            .unwrap_or_else(|error| panic!("DESCRIBE failed for {:?}: {error}", stmt.path));
        let rows: Vec<(String, String)> = prepared
            .query_map([], |row| {
                let name = row.get::<_, String>(0)?;
                let mut col_type = row.get::<_, String>(1)?;
                if col_type == "VARCHAR[]" {
                    col_type = "LIST(VARCHAR)".to_string();
                }
                Ok((name, col_type))
            })
            .expect("describe rows")
            .collect::<duckdb::Result<Vec<_>>>()
            .expect("collect describe rows");
        assert_eq!(
            rows, expected,
            "oracle: DuckDB's result schema for {:?} does not equal the declaration",
            stmt.path
        );
        described += 1;
    }
    assert!(described >= 5, "only {described} lake reads described");
}

#[test]
fn oracle_lake_writes_execute_and_roll_back() {
    let catalog = Catalog::load_dir(entities_dir()).expect("entities load");
    let manifest = manifest();
    let conn = lake_connection(&catalog);
    let mut executed = 0usize;

    for stmt in manifest
        .statements
        .iter()
        .filter(|stmt| stmt.store == "lake" && stmt.operation != "read")
    {
        let sql = substitute_params(&stmt.sql, stmt, &sample_literal);
        conn.execute_batch("BEGIN;").expect("begin oracle write");
        let result = conn.execute(&sql, []);
        let rollback = conn.execute_batch("ROLLBACK;");
        if let Err(error) = result {
            panic!("execute lake write {:?}: {error}", stmt.path);
        }
        rollback.expect("roll back oracle write");
        executed += 1;
    }
    assert!(executed >= 5, "only {executed} lake writes executed");
}
