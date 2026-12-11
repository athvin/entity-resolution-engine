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

fn substitute_params(stmt: &ManifestStatement, value: &dyn Fn(&ManifestParam) -> String) -> String {
    // DESCRIBE cannot type DuckLake's splice marker. Turn the manifest's exact
    // marker back into its named parameter, then apply the same pin removal.
    let sql = match (&stmt.snapshot_marker, &stmt.snapshot_param) {
        (Some(marker), Some(param)) => stmt.sql.replace(marker, &format!("${param}")),
        _ => stmt.sql.clone(),
    };
    let rewritten = rewrite_lake(&sql);
    let mut out = rewritten.sql;
    for (index, param) in stmt
        .params
        .iter()
        .filter(|param| Some(&param.name) != stmt.snapshot_param.as_ref())
        .enumerate()
    {
        let re = Regex::new(&format!(r"\${}\b", index + 1)).unwrap();
        let mut literal = value(param);
        if param.param_type == ColumnType::Varchar
            && Regex::new(&format!(r"(?i)\${}\s*::jsonb?", index + 1))
                .unwrap()
                .is_match(&out)
        {
            literal = "'{}'".to_string();
        }
        out = re.replace_all(&out, NoExpand(&literal)).to_string();
    }
    out
}

fn null_literal(param: &ManifestParam) -> String {
    format!("NULL::{}", param.param_type.ducklake_type())
}

fn sample_literal(param: &ManifestParam) -> String {
    match param.param_type {
        ColumnType::Varchar => "'2024-01-01 00:00:00'".to_string(),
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
    conn.execute_batch(
        "CREATE TEMP TABLE __candidate_key_src AS SELECT *, created_at AS captured_at FROM lake.main.candidate_keys WHERE false;
         CREATE TEMP TABLE __profile_run_src AS SELECT * FROM lake.main.profile_runs WHERE false;
         CREATE TEMP TABLE __column_profile_src AS SELECT *, created_at AS captured_at FROM lake.main.column_profiles WHERE false;
         CREATE TEMP TABLE __metric_src AS SELECT * FROM lake.main.metric_snapshots WHERE false;
         CREATE TEMP TABLE __metric_source_src AS SELECT * FROM lake.main.metric_snapshot_sources WHERE false;
         CREATE TEMP TABLE __profile_finding_src AS SELECT *, created_at AS captured_at FROM lake.main.profile_findings WHERE false;
         CREATE TEMP TABLE __quality_src AS SELECT * FROM lake.main.record_qualities WHERE false;
         CREATE TEMP TABLE __mem_src AS SELECT * FROM lake.main.entity_membership WHERE false;
         CREATE TEMP TABLE __membership_live AS SELECT * FROM lake.main.entity_membership WHERE false;
         CREATE TEMP TABLE __scored_src AS SELECT * FROM lake.main.scored_records WHERE false;
         CREATE TEMP TABLE __scored_live AS SELECT * FROM lake.main.scored_records WHERE false;
         CREATE TEMP TABLE __match_src AS SELECT * FROM lake.main.match_scores WHERE false;
         CREATE TEMP TABLE __event_src AS SELECT * FROM lake.main.entity_events WHERE false;
         CREATE TEMP TABLE __raw_src AS SELECT id, source_system, source_record_id, payload, content_hash, ingest_batch_id, 0::BIGINT AS seq FROM lake.main.raw_records WHERE false;
         CREATE TEMP TABLE __ent_src AS SELECT id AS entity_id, status, merged_into FROM lake.main.entities WHERE false;
         CREATE TEMP TABLE __live_models AS SELECT model_version, tf_snapshot_id FROM lake.main.match_scores WHERE false;
         CREATE TEMP TABLE __match_stale AS SELECT rec_a_key AS record_key, model_version, tf_snapshot_id, invalidated_at, invalidated_run_id AS run_id FROM lake.main.match_scores WHERE false;
         CREATE TEMP TABLE __retire_stamp AS SELECT invalidated_at, invalidated_run_id AS run_id FROM lake.main.match_scores WHERE false;",
    )
    .expect("create lake write sources");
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
        .filter(|stmt| stmt.store == Store::Duckdb.qualifier() && stmt.operation == "read")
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
        let described_sql = substitute_params(stmt, &null_literal);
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
        .filter(|stmt| stmt.store == Store::Duckdb.qualifier() && stmt.operation != "read")
    {
        let sql = substitute_params(stmt, &sample_literal);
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

#[test]
fn snapshot_substitution_uses_the_manifest_marker_and_parameter_name() {
    let stmt = ManifestStatement {
        path: PathBuf::from("entities/golden_record/read/test.sql"),
        entity: "golden_record".to_string(),
        operation: "read".to_string(),
        store: "lake".to_string(),
        sql: "SELECT $1 AS id, '{snapshot}' AS note FROM lake.main.golden_records AT (VERSION => {snapshot_})".to_string(),
        snapshot_param: Some("snap".to_string()),
        snapshot_marker: Some("{snapshot_}".to_string()),
        params: vec![
            ManifestParam {
                name: "snap".to_string(),
                param_type: ColumnType::Bigint,
                nullable: false,
            },
            ManifestParam {
                name: "after".to_string(),
                param_type: ColumnType::Varchar,
                nullable: false,
            },
        ],
        returns: vec![],
    };
    let sql = substitute_params(&stmt, &null_literal);
    assert!(sql.contains("NULL::VARCHAR AS id"), "{sql}");
    assert!(sql.contains("'{snapshot}' AS note"), "{sql}");
    assert!(!sql.contains("{snapshot_}"), "{sql}");
    assert!(!sql.contains("VERSION"), "{sql}");
}
