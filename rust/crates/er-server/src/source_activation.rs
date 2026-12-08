//! Bind each training, rebuild and import attempt to the configuration accepted
//! with its sample. The control plane owns this association. Pods receive an
//! ordinary configuration path through their existing work orders.

pub(super) mod command;
mod sample;

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use tempfile::NamedTempFile;
use thiserror::Error;
use tokio_postgres::Client;

use crate::dags::JobKind;

#[derive(Debug, Error)]
pub(super) enum ConfigError {
    #[error("reading the accepted configuration")]
    Database(#[from] tokio_postgres::Error),
    #[error("the dataset has no committed configuration")]
    MissingConfig,
    #[error("the activation has no drop root")]
    MissingRoot,
    #[error("the activation has no dataset environment")]
    MissingEnvironment,
    #[error("preparing the accepted configuration")]
    Join(#[from] tokio::task::JoinError),
    #[error("publishing the accepted configuration file")]
    File(#[from] io::Error),
}

/// A committed receipt is also the recovery record for the legacy shared
/// config file. A restart repeats the projection. The dataset lock ensures a
/// late retry always mirrors the current publication, even after a rollback.
pub(super) async fn project_active(
    client: &mut Client,
    dataset_id: &str,
    receipt_id: &str,
) -> Result<(), ConfigError> {
    let tx = client.transaction().await?;
    let dataset = er_entities::dataset::read::lock_for_source_draft(&tx, dataset_id)
        .await?
        .into_iter()
        .next()
        .ok_or(ConfigError::MissingConfig)?;
    let version = dataset
        .active_config_version
        .ok_or(ConfigError::MissingConfig)?;
    let row = er_entities::config_version::read::by_version(&tx, dataset_id, version)
        .await?
        .into_iter()
        .next()
        .ok_or(ConfigError::MissingConfig)?;
    er_obs::spawn_blocking_in_span(move || {
        super::write_config_file(&dataset.config_path, &row.yaml)
    })
    .await??;
    er_entities::source_activation::update::finish_projection(&tx, receipt_id, dataset_id).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn recover_projections(client: &mut Client) -> Result<(), tokio_postgres::Error> {
    for receipt in er_entities::source_activation::read::pending_projection(client).await? {
        if let Err(error) = project_active(client, &receipt.dataset_id, &receipt.id).await {
            er_entities::source_activation::update::retry_projection(
                client,
                &receipt.id,
                &receipt.dataset_id,
            )
            .await?;
            tracing::warn!(er.dataset_id = %receipt.dataset_id, error = %crate::errfmt::chain(&error), "source activation configuration refresh will retry");
        }
    }
    Ok(())
}

/// Resolve the configuration when the work order is built, including after a
/// restart. Rows for jobs accepted before this feature retain the dataset's
/// usual configuration path.
pub(super) async fn bind_configuration(
    client: &Client,
    kind: JobKind,
    org_id: &str,
    dataset_id: Option<&str>,
    job_id: &str,
    drop_root: Option<&str>,
    env: &mut Value,
) -> Result<(), ConfigError> {
    let Some(dataset_id) = dataset_id else {
        return Ok(());
    };
    if !matches!(
        kind,
        JobKind::Train | JobKind::RunAllFull | JobKind::RunAllIncremental
    ) {
        return Ok(());
    }
    let rows =
        er_entities::source_activation::read::config_for_job(client, org_id, dataset_id, job_id)
            .await?;
    let Some(version) = rows.into_iter().next() else {
        return Ok(());
    };
    let root = PathBuf::from(drop_root.ok_or(ConfigError::MissingRoot)?);
    let path =
        er_obs::spawn_blocking_in_span(move || publish_snapshot(&root, &version.yaml)).await??;
    let env = env.as_object_mut().ok_or(ConfigError::MissingEnvironment)?;
    env.insert(
        "ER_CONFIG_PATH".into(),
        Value::String(path.to_string_lossy().into_owned()),
    );
    Ok(())
}

/// The exact YAML bytes determine the path because column order matters to
/// ingestion. The immutable file is shared by every stage, even if the active
/// configuration changes between two attempts. PostgreSQL can reconstruct it.
fn publish_snapshot(root: &Path, yaml: &str) -> io::Result<PathBuf> {
    let directory = root.join(".activation-configs");
    match fs::create_dir(&directory) {
        Ok(()) => File::open(root)?.sync_all()?,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(&directory)?.is_dir() {
                return Err(io::Error::other(
                    "invalid activation configuration directory",
                ));
            }
        }
        Err(error) => return Err(error),
    }
    let path = directory.join(format!("{}.yaml", crate::pg::hash_secret(yaml)));
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && fs::read(&path)? == yaml.as_bytes() => {
            return Ok(path);
        }
        Ok(_) => return Err(io::Error::other("conflicting activation configuration")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut temp = NamedTempFile::new_in(&directory)?;
    temp.write_all(yaml.as_bytes())?;
    temp.as_file().sync_all()?;
    match temp.persist_noclobber(&path) {
        Ok(_) => {}
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(&path)?.is_file() || fs::read(&path)? != yaml.as_bytes() {
                return Err(io::Error::other("conflicting activation configuration"));
            }
        }
        Err(error) => return Err(error.error),
    }
    File::open(&directory)?.sync_all()?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_attempts_share_one_configuration_and_column_order_survives() {
        let root = tempfile::tempdir().unwrap();
        let original = "columns:\n  given_name: First\n  email: Mail\n";
        let mut paths = std::thread::scope(|scope| {
            (0..8)
                .map(|_| scope.spawn(|| publish_snapshot(root.path(), original).unwrap()))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect::<Vec<_>>()
        });
        let path = paths.pop().unwrap();
        assert!(paths.iter().all(|p| *p == path));
        let later = publish_snapshot(
            root.path(),
            "columns:\n  email: Mail\n  given_name: First\n",
        )
        .unwrap();
        assert_ne!(later, path);
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        fs::write(&path, "damaged").unwrap();
        assert!(publish_snapshot(root.path(), original).is_err());
    }
}
