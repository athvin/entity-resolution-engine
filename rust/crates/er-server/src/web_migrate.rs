//! Release-time upgrade of the web database, compatible with Drizzle history.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio_postgres::{Client, Transaction};

const BUNDLE: &str = include_str!("../ddl/web_migrations.json");

#[derive(Deserialize)]
struct Migration<'a> {
    tag: &'a str,
    when: i64,
    sql: String,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("reading the compiled web migration history")]
    Bundle(#[from] serde_json::Error),
    #[error("reading or updating the web migration journal")]
    Journal(#[from] tokio_postgres::Error),
    #[error("the web migration journal differs at entry {entry}")]
    Diverged { entry: usize },
    #[error("applying web migration {tag}")]
    Apply {
        tag: String,
        source: tokio_postgres::Error,
    },
}

/// Apply missing web migrations and return their count. A compatible newer
/// journal is left alone when an older release is restored.
///
/// # Errors
/// Returns an error if the journal diverged or PostgreSQL refuses a migration.
pub async fn migrate(client: &mut Client) -> Result<usize, Error> {
    let migrations: Vec<Migration<'_>> = serde_json::from_str(BUNDLE)?;
    let tx = client.transaction().await?;
    // Releases retry failed hook Jobs. Bound DDL waits so a pending lock cannot
    // hold up application statements for the lifetime of the Job.
    tx.batch_execute("SET LOCAL lock_timeout = '5s'").await?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtext('erweb.schema.release'))",
        &[],
    )
    .await?;
    tx.batch_execute(
        "CREATE SCHEMA IF NOT EXISTS drizzle;
         CREATE TABLE IF NOT EXISTS drizzle.__drizzle_migrations (
           id serial PRIMARY KEY, hash text NOT NULL, created_at bigint
         )",
    )
    .await?;
    let history = tx
        .query(
            "SELECT hash, created_at FROM drizzle.__drizzle_migrations ORDER BY created_at, id",
            &[],
        )
        .await?;
    let hashes: Vec<_> = migrations
        .iter()
        .map(|m| hex::encode(Sha256::digest(&m.sql)))
        .collect();
    let mut last = 0;
    for (idx, row) in history.iter().enumerate() {
        let time: Option<i64> = row.get("created_at");
        let Some(time) = time.filter(|time| *time > last) else {
            return Err(Error::Diverged { entry: idx });
        };
        let hash: &str = row.get("hash");
        if let Some(migration) = migrations.get(idx)
            && (time != migration.when || hash != hashes[idx])
        {
            return Err(Error::Diverged { entry: idx });
        }
        last = time;
    }
    let mut applied = 0;
    for (migration, hash) in migrations.iter().zip(&hashes).skip(history.len()) {
        apply(&tx, migration, hash).await?;
        applied += 1;
    }
    tx.commit().await?;
    Ok(applied)
}

async fn apply(tx: &Transaction<'_>, migration: &Migration<'_>, hash: &str) -> Result<(), Error> {
    tx.batch_execute(&migration.sql)
        .await
        .map_err(|source| Error::Apply {
            tag: migration.tag.to_owned(),
            source,
        })?;
    tx.execute(
        "INSERT INTO drizzle.__drizzle_migrations (hash, created_at) VALUES ($1, $2)",
        &[&hash, &migration.when],
    )
    .await?;
    Ok(())
}
