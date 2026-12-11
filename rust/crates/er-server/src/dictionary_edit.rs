//! Persist an org dictionary and the rebuild that applies it.

use std::collections::BTreeSet;
use std::path::Path;

use axum::response::Response;
use serde_json::json;

use crate::web_mutation_audit::ImpersonatedMutation;
use crate::{AppState, Principal, pg};

#[derive(Clone, Copy)]
pub(super) struct Dictionary {
    env_key: &'static str,
    file_name: &'static str,
    header: &'static str,
    job_key: &'static str,
    audit_action: &'static str,
    audit_count: &'static str,
    description: &'static str,
    dataset_path: bool,
}

pub(super) const LEXICON: Dictionary = Dictionary {
    env_key: "ER_LEXICON_PATH",
    file_name: "lexicon.csv",
    header: "variant_a,variant_b\n",
    job_key: "lexicon-apply",
    audit_action: "lexicon.update",
    audit_count: "pairs",
    description: "lexicon",
    dataset_path: false,
};

pub(super) const IGNORE_WORDS: Dictionary = Dictionary {
    env_key: "ER_IGNORE_WORDS_PATH",
    file_name: "ignore_words.csv",
    header: "word,dictionary\n",
    job_key: "ignore-words-apply",
    audit_action: "ignore_words.update",
    audit_count: "rows",
    description: "dictionary",
    dataset_path: true,
};

pub(super) enum Failure {
    Unavailable,
    Connect(Box<Response>),
    Database(tokio_postgres::Error),
    Missing(String),
    Conflict(String),
    Environment(pg::EnvWriteError),
    File(String),
}

pub(super) async fn apply(
    state: &AppState,
    principal: &Principal,
    (org, ds): (&str, &str),
    dictionary: Dictionary,
    rows: &BTreeSet<(String, String)>,
    staff: Option<&ImpersonatedMutation>,
) -> Result<String, Failure> {
    let dsn = state.dsn.as_deref().ok_or(Failure::Unavailable)?;
    let mut client = crate::connect_pg(dsn).await.map_err(Failure::Connect)?;
    pg::set_actor(&client, &principal.actor)
        .await
        .map_err(Failure::Database)?;
    let tx = client.transaction().await.map_err(Failure::Database)?;
    let org_row = er_entities::org::read::lock_for_dictionary_edit(&tx, org)
        .await
        .map_err(Failure::Database)?
        .into_iter()
        .next()
        .ok_or_else(|| Failure::Missing(format!("no org '{org}'")))?;
    if org_row.state != "active" {
        return Err(Failure::Conflict(format!(
            "org '{org}' is {}; {} edits are accepted only when active",
            org_row.state, dictionary.description,
        )));
    }
    let dataset = er_entities::dataset::read::by_org_and_name(&tx, &org_row.id, ds)
        .await
        .map_err(Failure::Database)?
        .into_iter()
        .next()
        .filter(|row| row.state != "purging")
        .ok_or_else(|| Failure::Missing(format!("no dataset '{ds}' in org '{org}'")))?;
    let env = if dictionary.dataset_path {
        &dataset.env
    } else {
        &org_row.env
    };
    let existing = env
        .get(dictionary.env_key)
        .and_then(serde_json::Value::as_str);
    let path = if let Some(path) = existing {
        path.to_owned()
    } else {
        let config = org_row
            .env
            .get("ER_CONFIG_PATH")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                Failure::Conflict(format!(
                    "org has no {}, and no ER_CONFIG_PATH to derive one from",
                    dictionary.env_key,
                ))
            })?;
        let path = crate::sibling_path(config, dictionary.file_name);
        let settings = json!({ (dictionary.env_key): path });
        pg::merge_org_env(&tx, org, &settings)
            .await
            .map_err(Failure::Environment)?;
        pg::merge_dataset_envs(&tx, &org_row.id, &settings)
            .await
            .map_err(Failure::Environment)?;
        path
    };
    let job = pg::enqueue(
        &tx,
        &org_row.id,
        Some(&dataset.id),
        "run_all_full",
        0,
        Some(&format!("{}:{}", dictionary.job_key, er_ids::new_v7())),
        Some(&json!({ "skip_ingest": true })),
        principal.provenance(),
    )
    .await
    .map_err(Failure::Database)?;
    pg::audit(
        &tx,
        &principal.actor,
        Some(org),
        None,
        dictionary.audit_action,
        &json!({ (dictionary.audit_count): rows.len() }),
    )
    .await
    .map_err(Failure::Database)?;
    if let Some(audit) = staff {
        audit.record(&tx).await.map_err(Failure::Database)?;
    }

    let mut csv = String::from(dictionary.header);
    for (left, right) in rows {
        csv.push_str(left);
        csv.push(',');
        csv.push_str(right);
        csv.push('\n');
    }
    let path = Path::new(&path);
    let previous = match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(file_error(dictionary, error)),
    };
    if let Err(error) = crate::write_config_bytes(path, csv.as_bytes()) {
        restore_file(path, previous.as_deref());
        return Err(file_error(dictionary, error));
    }
    if let Err(error) = tx.commit().await {
        // A server error is a definite rollback. A disconnected commit may
        // already have reached PostgreSQL, so leave the file to its receipt.
        if error.as_db_error().is_some() {
            restore_file(path, previous.as_deref());
        }
        return Err(Failure::Database(error));
    }
    if staff.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(job.id)
}

fn restore_file(path: &Path, previous: Option<&[u8]>) {
    let result = match previous {
        Some(bytes) => crate::write_config_bytes(path, bytes),
        None => std::fs::remove_file(path).or_else(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(error)
            }
        }),
    };
    if let Err(error) = result {
        tracing::error!(%error, "restoring dictionary after failed write");
    }
}

fn file_error(dictionary: Dictionary, error: std::io::Error) -> Failure {
    Failure::File(format!("{} write: {error}", dictionary.description))
}
