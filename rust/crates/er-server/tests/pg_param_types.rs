//! Every declared Postgres statement binds and returns the generated manifest's shape.
//!
//! DataFusion cannot know what type Postgres infers for a parameter or every
//! result column. Preparing the analyser's exact positional SQL against the real
//! reconciled schema catches that divergence at PR time. The manifest is generated
//! by `er-entity gen`; this test deliberately has no YAML parser or SQL rewriter
//! of its own.
//!
//! Gated on `ER_TEST_PG_DSN`; one `#[tokio::test]`.

use std::path::PathBuf;

use er_entity_spec::ColumnType;
use er_server::pg;
use tokio_postgres::types::{ToSql, Type};

use crate::common;

#[derive(Debug, serde::Deserialize)]
struct Manifest {
    statements: Vec<Declared>,
}

#[derive(Debug, serde::Deserialize)]
struct Declared {
    path: PathBuf,
    store: String,
    sql: String,
    params: Vec<Param>,
    returns: Vec<ReturnColumn>,
}

#[derive(Debug, serde::Deserialize)]
struct Param {
    name: String,
    #[serde(rename = "type")]
    param_type: ColumnType,
}

#[derive(Debug, serde::Deserialize)]
struct ReturnColumn {
    name: String,
    #[serde(rename = "type")]
    col_type: ColumnType,
}

/// Whether the Rust type the emitter binds for `declared` accepts `inferred`.
fn binds(declared: ColumnType, inferred: &Type) -> bool {
    match declared {
        ColumnType::Varchar => <&str as ToSql>::accepts(inferred),
        ColumnType::Json => <serde_json::Value as ToSql>::accepts(inferred),
        ColumnType::Bigint => <i64 as ToSql>::accepts(inferred),
        ColumnType::Double => <f64 as ToSql>::accepts(inferred),
        ColumnType::Boolean => <bool as ToSql>::accepts(inferred),
        ColumnType::Date => <chrono::NaiveDate as ToSql>::accepts(inferred),
        ColumnType::Timestamp => <chrono::DateTime<chrono::Utc> as ToSql>::accepts(inferred),
        ColumnType::ListVarchar => <&[String] as ToSql>::accepts(inferred),
    }
}

fn returns(declared: ColumnType, actual: &Type) -> bool {
    let expected = match declared {
        ColumnType::Varchar => Type::TEXT,
        ColumnType::Json => Type::JSONB,
        ColumnType::Bigint => Type::INT8,
        ColumnType::Double => Type::FLOAT8,
        ColumnType::Boolean => Type::BOOL,
        ColumnType::Date => Type::DATE,
        ColumnType::Timestamp => Type::TIMESTAMPTZ,
        ColumnType::ListVarchar => Type::TEXT_ARRAY,
    };
    expected == *actual
}

fn declared_statements() -> Vec<Declared> {
    const MANIFEST: &str = include_str!("../../er-entities/statement_manifest.json");
    serde_json::from_str::<Manifest>(MANIFEST)
        .expect("the generated statement manifest parses")
        .statements
        .into_iter()
        .filter(|statement| statement.store == "public")
        .collect()
}

#[tokio::test]
async fn every_control_plane_statement_binds_and_returns_its_declared_types() {
    let Some(db) = common::fresh_db("param_types").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;

    let statements = declared_statements();
    assert!(
        statements.len() > 100,
        "found only {} Postgres statements; the manifest is wrong",
        statements.len()
    );
    let mut failures = Vec::new();
    let mut checked = 0;
    for stmt in &statements {
        let prepared = match client.prepare(&stmt.sql).await {
            Ok(prepared) => prepared,
            Err(error) => {
                failures.push(format!(
                    "{}: does not prepare: {}",
                    stmt.path.display(),
                    er_server::errfmt::chain(&error)
                ));
                continue;
            }
        };
        let inferred = prepared.params();
        if inferred.len() == stmt.params.len() {
            for (declared, ty) in stmt.params.iter().zip(inferred) {
                let name = &declared.name;
                checked += 1;
                if !binds(declared.param_type, ty) {
                    failures.push(format!(
                        "{}: ${name} is declared {:?} but Postgres infers {ty} — cast it in the SQL",
                        stmt.path.display(),
                        declared.param_type,
                    ));
                }
            }
        } else {
            failures.push(format!(
                "{}: declares {} parameter(s), Postgres sees {}",
                stmt.path.display(),
                stmt.params.len(),
                inferred.len()
            ));
        }
        let actual = prepared.columns();
        if actual.len() != stmt.returns.len() {
            failures.push(format!(
                "{}: declares {} result column(s), Postgres sees {}",
                stmt.path.display(),
                stmt.returns.len(),
                actual.len()
            ));
            continue;
        }
        for (declared, actual) in stmt.returns.iter().zip(actual) {
            if declared.name != actual.name() {
                failures.push(format!(
                    "{}: result column is {}, declaration says {}",
                    stmt.path.display(),
                    actual.name(),
                    declared.name
                ));
            }
            if !returns(declared.col_type, actual.type_()) {
                failures.push(format!(
                    "{}: result column {} is {:?}, Postgres returns {}",
                    stmt.path.display(),
                    declared.name,
                    declared.col_type,
                    actual.type_()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} statements have a real-Postgres contract mismatch:\n{}",
        failures.len(),
        statements.len(),
        failures.join("\n")
    );
    eprintln!(
        "checked {checked} parameters and every result column across {} statements",
        statements.len()
    );
}
