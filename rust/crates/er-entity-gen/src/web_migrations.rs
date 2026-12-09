//! Bundle the committed Drizzle history inside the Rust build context.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WebMigrationError {
    #[error("reading web migration input {path:?}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("reading the web migration journal")]
    Journal(#[source] serde_json::Error),
    #[error("invalid web migration journal: {0}")]
    Invalid(&'static str),
    #[error("serializing the web migration bundle")]
    Serialize(#[source] serde_json::Error),
}

#[derive(Deserialize)]
struct Journal {
    dialect: String,
    entries: Vec<JournalEntry>,
}

#[derive(Deserialize)]
struct JournalEntry {
    idx: usize,
    when: i64,
    tag: String,
}

#[derive(Serialize)]
struct Migration {
    tag: String,
    when: i64,
    sql: String,
}

fn read(path: PathBuf) -> Result<String, WebMigrationError> {
    fs::read_to_string(&path).map_err(|source| WebMigrationError::Read { path, source })
}

/// Preserve the exact SQL and timestamps that the legacy migrator hashes and
/// records. The emitted file is consumed by the Rust deployment hook.
///
/// # Errors
/// Returns an error for an unreadable or invalid journal or SQL file.
pub fn emit_web_migrations(directory: &Path) -> Result<String, WebMigrationError> {
    let journal: Journal = serde_json::from_str(&read(directory.join("meta/_journal.json"))?)
        .map_err(WebMigrationError::Journal)?;
    if journal.dialect != "postgresql" || journal.entries.is_empty() {
        return Err(WebMigrationError::Invalid(
            "expected a nonempty PostgreSQL journal",
        ));
    }
    let mut last = 0;
    let mut migrations = Vec::with_capacity(journal.entries.len());
    for (idx, entry) in journal.entries.into_iter().enumerate() {
        if idx != entry.idx || entry.when <= last {
            return Err(WebMigrationError::Invalid("entries are out of order"));
        }
        if entry.tag.is_empty()
            || !entry
                .tag
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return Err(WebMigrationError::Invalid("invalid migration name"));
        }
        let sql = read(directory.join(format!("{}.sql", entry.tag)))?;
        migrations.push(Migration {
            tag: entry.tag,
            when: entry.when,
            sql,
        });
        last = entry.when;
    }
    let json = serde_json::to_string_pretty(&migrations).map_err(WebMigrationError::Serialize)?;
    Ok(json + "\n")
}
