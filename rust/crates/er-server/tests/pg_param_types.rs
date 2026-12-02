//! #1384: every declared Postgres statement's parameters bind.
//!
//! `er-entity analyse` plans each statement, but it cannot know what type
//! Postgres INFERS for a parameter — only a real Postgres does. A declared
//! `bigint` used where Postgres infers `float8` (`make_interval(secs => $x)`)
//! planned cleanly and then failed on every call with
//! `WrongType { postgres: Float8, rust: "i64" }`: the spot-reclaim requeue and
//! the capacity wait were broken that way until #1383, and nothing had executed
//! them.
//!
//! So this prepares every control-plane statement against the reconciled
//! schema and asks, for each parameter, whether the Rust type the emitter binds
//! for its declared type (`er-sql-check`'s `param_arg_type`) `accepts` the type
//! Postgres inferred. A statement whose parameter does not bind fails here, at
//! PR time, instead of in production.
//!
//! Gated on `ER_TEST_PG_DSN`; one `#[tokio::test]`.

use std::path::PathBuf;

use er_entity_spec::{Catalog, ColumnType, Store};
use er_server::pg;
use tokio_postgres::types::{ToSql, Type};

use crate::common;

/// Whether the Rust type the emitter binds for `declared` accepts `inferred`.
/// Mirrors `er-sql-check/src/emit.rs` `param_arg_type`; a declared type added
/// there without a row here fails the match below at compile time.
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

struct Declared {
    path: PathBuf,
    sql: String,
    params: Vec<(String, ColumnType)>,
}

/// Every Postgres statement, with its parameters in yaml order and its SQL
/// rewritten to positional `$N` in that order — the emitter's rule.
fn declared_statements() -> Vec<Declared> {
    let entities = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../entities");
    let catalog = Catalog::load_dir(&entities).expect("the entity catalog loads");
    let param_line = regex_lite::Regex::new(
        r"^\s*-\s*\{\s*name:\s*([a-z_0-9]+)\s*,\s*type:\s*([a-z<>]+)\s*(?:,[^}]*)?\}\s*$",
    )
    .unwrap();
    let mut out = Vec::new();
    for entity in catalog.entities() {
        if !entity.has_store(Store::Postgres) {
            continue;
        }
        for op in ["create", "read", "update", "delete"] {
            let dir = entities.join(&entity.name).join(op);
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut yamls: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
                .collect();
            yamls.sort();
            for yaml in yamls {
                let text = std::fs::read_to_string(&yaml).unwrap();
                let mut params = Vec::new();
                let mut in_params = false;
                let mut declared_lines = 0;
                for line in text.lines() {
                    if line.starts_with("params:") {
                        in_params = true;
                        continue;
                    }
                    if in_params {
                        if !line.starts_with(' ') && !line.trim().is_empty() {
                            in_params = false;
                            continue;
                        }
                        if line.trim_start().starts_with('-') {
                            declared_lines += 1;
                            if let Some(c) = param_line.captures(line) {
                                params.push((
                                    c[1].to_string(),
                                    c[2].parse::<ColumnType>()
                                        .unwrap_or_else(|e| panic!("{}: {e:?}", yaml.display())),
                                ));
                            }
                        }
                    }
                }
                assert_eq!(
                    params.len(),
                    declared_lines,
                    "{}: a params entry this test cannot read; extend the parser rather than skip it",
                    yaml.display()
                );
                let mut sql = std::fs::read_to_string(yaml.with_extension("sql")).unwrap();
                for (i, (name, _)) in params.iter().enumerate() {
                    let re = regex_lite::Regex::new(&format!(r"\${name}\b")).unwrap();
                    sql = re
                        .replace_all(&sql, regex_lite::NoExpand(&format!("${}", i + 1)))
                        .into_owned();
                }
                out.push(Declared {
                    path: yaml,
                    sql,
                    params,
                });
            }
        }
    }
    out
}

#[tokio::test]
async fn every_control_plane_statement_binds_its_declared_parameter_types() {
    let Some(db) = common::fresh_db("param_types").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let statements = declared_statements();
    assert!(
        statements.len() > 100,
        "found only {} Postgres statements; the walker is wrong, not the catalog",
        statements.len()
    );
    let mut failures = Vec::new();
    let mut checked = 0;
    for stmt in &statements {
        let prepared = match client.prepare(&stmt.sql).await {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!(
                    "{}: does not prepare: {}",
                    stmt.path.display(),
                    er_server::errfmt::chain(&e)
                ));
                continue;
            }
        };
        let inferred = prepared.params();
        if inferred.len() != stmt.params.len() {
            failures.push(format!(
                "{}: declares {} parameter(s), Postgres sees {}",
                stmt.path.display(),
                stmt.params.len(),
                inferred.len()
            ));
            continue;
        }
        for ((name, declared), ty) in stmt.params.iter().zip(inferred) {
            checked += 1;
            if !binds(*declared, ty) {
                failures.push(format!(
                    "{}: ${name} is declared {declared:?} (bound as its Rust type) but Postgres infers {ty} — every call fails with WrongType; cast it in the SQL, e.g. ${name}::bigint",
                    stmt.path.display()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} statements have parameters that will not bind:\n{}",
        failures.len(),
        statements.len(),
        failures.join("\n")
    );
    eprintln!(
        "checked {checked} parameters across {} statements",
        statements.len()
    );
}
