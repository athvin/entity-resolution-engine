//! Dataset and org purge (#544): the data-deletion half of offboarding.
//!
//! A `DELETE` on a dataset (admin) or an org (operator) flips the row to
//! `purging` — every tenant route 404s it from that moment — and queues a purge
//! job that may not be claimed before the grace period ends (`not_before`). An
//! org purge also revokes every key at request time, so an offboarded tenant
//! stops authenticating immediately rather than when its data goes.
//!
//! The job is a control task: it opens no lake. It removes what provisioning
//! created, read from the dataset's own `env` rather than recomputed from the
//! profile, so a dataset provisioned under an older layout is still found:
//!
//! - **local mode** — the data directory, the catalog file (and its sidecars),
//!   the config file, and the dataset's own directory;
//! - **postgres mode** — the dataset's DuckLake metadata schema in the org's
//!   catalog database (`DROP SCHEMA … CASCADE`), its object-store data prefix,
//!   and for an org purge the catalog database itself (`DROP DATABASE`).
//!
//! The rows stay, in state `purging`: the audit trail and the job history are
//! the record that the data was removed, and a row is what turns the next
//! request for that name into a 404 instead of an auto-provision.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pg;
use crate::provision::{Mode, Profile};

/// The grace period between a purge request and the data being dropped, when
/// `ER_PURGE_GRACE_HOURS` does not say otherwise. Seven days: long enough for
/// an operator to cancel a mistaken request (cancel the queued job, resume the
/// row), short enough that "deleted" means deleted within a week.
pub const DEFAULT_GRACE_HOURS: i64 = 24 * 7;

/// The grace period in seconds: `ER_PURGE_GRACE_HOURS`, or the default.
#[must_use]
pub fn grace_seconds() -> i64 {
    std::env::var("ER_PURGE_GRACE_HOURS")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|h| *h >= 0)
        .unwrap_or(DEFAULT_GRACE_HOURS)
        * 3600
}

/// What a purge removed, recorded as the job's counters.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Each thing removed, as a human-readable target (`dir …`, `schema …`,
    /// `s3://…`, `database …`). Absent targets are not listed: a purge retried
    /// after a partial run reports what it did this time.
    pub removed: Vec<String>,
    /// Objects deleted under an object-store prefix.
    pub objects_deleted: u64,
}

fn env_str<'a>(env: &'a Value, key: &str) -> Option<&'a str> {
    env.get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
}

/// Remove `path` (file or directory) if it exists, recording it.
fn remove_path(path: &Path, report: &mut Report) -> Result<(), String> {
    let result = if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    match result {
        Ok(()) => {
            report.removed.push(format!("{}", path.display()));
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("remove {}: {e}", path.display())),
    }
}

/// Split `s3://bucket/prefix` into its parts; `None` for anything else.
#[must_use]
pub fn parse_s3(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("s3://")?;
    let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
    if bucket.is_empty() {
        return None;
    }
    Some((bucket.to_string(), prefix.trim_end_matches('/').to_string()))
}

/// Delete every object under `s3://bucket/prefix/`, with the process's own
/// credentials. Refuses an empty prefix: a purge must never be able to empty a
/// whole bucket.
async fn delete_s3_prefix(bucket: &str, prefix: &str, report: &mut Report) -> Result<(), String> {
    if prefix.is_empty() {
        return Err(format!(
            "refusing to purge the whole bucket s3://{bucket}/: the data path names no prefix"
        ));
    }
    let https = aws_smithy_http_client::Builder::new()
        .tls_provider(aws_smithy_http_client::tls::Provider::Rustls(
            aws_smithy_http_client::tls::rustls_provider::CryptoMode::Ring,
        ))
        .build_https();
    let config = aws_config::defaults(aws_config::BehaviorVersion::latest())
        .http_client(https)
        .load()
        .await;
    let client = aws_sdk_s3::Client::new(&config);
    let scoped = format!("{prefix}/");
    let mut token: Option<String> = None;
    loop {
        let page = client
            .list_objects_v2()
            .bucket(bucket)
            .prefix(&scoped)
            .set_continuation_token(token.clone())
            .send()
            .await
            .map_err(|e| {
                format!(
                    "list s3://{bucket}/{scoped}: {}",
                    aws_sdk_s3::error::DisplayErrorContext(&e)
                )
            })?;
        let keys: Vec<aws_sdk_s3::types::ObjectIdentifier> = page
            .contents()
            .iter()
            .filter_map(|o| o.key())
            .filter_map(|k| {
                aws_sdk_s3::types::ObjectIdentifier::builder()
                    .key(k)
                    .build()
                    .ok()
            })
            .collect();
        if !keys.is_empty() {
            let n = keys.len() as u64;
            let delete = aws_sdk_s3::types::Delete::builder()
                .set_objects(Some(keys))
                .quiet(true)
                .build()
                .map_err(|e| format!("build the delete request: {e}"))?;
            client
                .delete_objects()
                .bucket(bucket)
                .delete(delete)
                .send()
                .await
                .map_err(|e| {
                    format!(
                        "delete under s3://{bucket}/{scoped}: {}",
                        aws_sdk_s3::error::DisplayErrorContext(&e)
                    )
                })?;
            report.objects_deleted += n;
        }
        match page.next_continuation_token() {
            Some(next) => token = Some(next.to_string()),
            None => break,
        }
    }
    report.removed.push(format!("s3://{bucket}/{scoped}"));
    Ok(())
}

/// Remove one dataset's lake, data and files. The dataset must already be
/// `purging`: a row an operator resumed during the grace period is not purged.
///
/// # Errors
/// The dataset is missing or not `purging`, or a removal failed — each named.
pub async fn purge_dataset(
    client: &tokio_postgres::Client,
    profile: &Profile,
    org_id: &str,
    dataset_id: &str,
) -> Result<Report, String> {
    let dataset = pg::get_dataset_by_id(client, dataset_id)
        .await
        .map_err(|e| format!("reading the dataset: {}", crate::errfmt::chain(&e)))?
        .filter(|d| d.org_id == org_id)
        .ok_or_else(|| "the dataset this job purges no longer exists".to_string())?;
    if dataset.state != "purging" {
        return Err(format!(
            "dataset '{}' is {}, not purging — the request was withdrawn, so nothing is removed",
            dataset.name, dataset.state
        ));
    }
    let mut report = Report::default();
    remove_dataset_storage(profile, &dataset, &mut report).await?;
    Ok(report)
}

async fn remove_dataset_storage(
    profile: &Profile,
    dataset: &pg::DatasetDetail,
    report: &mut Report,
) -> Result<(), String> {
    // The env a lake is opened with: the catalog-role password merged in
    // memory, because the schema drop below connects as the tenant (#1815).
    let opened = dataset.lake_env();
    let env = &opened;
    let data_path = env_str(env, "ER_LAKE_DATA_PATH");
    match profile.mode {
        Mode::Local => {
            if let Some(data) = data_path {
                remove_path(Path::new(data), report)?;
            }
            if let Some(catalog) = env_str(env, "ER_LAKE_CATALOG") {
                let catalog = Path::new(catalog);
                // The catalog file and its sidecars (`.wal`, …).
                if let (Some(dir), Some(name)) = (catalog.parent(), catalog.file_name()) {
                    let name = name.to_string_lossy().into_owned();
                    if let Ok(entries) = std::fs::read_dir(dir) {
                        for entry in entries.flatten() {
                            if entry.file_name().to_string_lossy().starts_with(&name) {
                                remove_path(&entry.path(), report)?;
                            }
                        }
                    }
                }
            }
            remove_path(Path::new(&dataset.config_path), report)?;
            // A named dataset lives in its own directory under the org's; the
            // default dataset shares the org's directory, which only an org
            // purge removes.
            if let Some(dir) = Path::new(&dataset.config_path).parent()
                && dir.file_name().is_some_and(|n| n == dataset.name.as_str())
                && dir.starts_with(&profile.root)
            {
                remove_path(dir, report)?;
            }
        }
        Mode::Postgres => {
            if let (Some(catalog), Some(schema)) = (
                env_str(env, "ER_LAKE_CATALOG"),
                env_str(env, "ER_LAKE_CATALOG_SCHEMA"),
            ) {
                crate::dispatcher::drop_catalog_schema(catalog, schema).await?;
                report.removed.push(format!("schema {schema}"));
            }
            if let Some((bucket, prefix)) = data_path.and_then(parse_s3) {
                // Only an S3 purge needs to carry the AWS SDK futures in the control task.
                Box::pin(delete_s3_prefix(&bucket, &prefix, report)).await?;
            } else if let Some(data) = data_path {
                remove_path(Path::new(data), report)?;
            }
            remove_path(Path::new(&dataset.config_path), report)?;
        }
    }
    Ok(())
}

/// Remove every dataset of an org, then the org's own workspace and, in
/// postgres mode, its catalog database. The org must already be `purging`.
///
/// # Errors
/// The org is missing or not `purging`, or a removal failed.
pub async fn purge_org(
    client: &tokio_postgres::Client,
    profile: &Profile,
    org_id: &str,
) -> Result<Report, String> {
    let org = pg::get_org_by_id(client, org_id)
        .await
        .map_err(|e| format!("reading the org: {}", crate::errfmt::chain(&e)))?
        .ok_or_else(|| "the org this job purges no longer exists".to_string())?;
    if org.state != "purging" {
        return Err(format!(
            "org '{}' is {}, not purging — the request was withdrawn, so nothing is removed",
            org.name, org.state
        ));
    }
    let datasets = pg::list_datasets(client, org_id)
        .await
        .map_err(|e| format!("listing the org's datasets: {}", crate::errfmt::chain(&e)))?;
    let mut report = Report::default();
    // A listed dataset carries no catalog password (only the single-row
    // loaders fill it); the org's own is the same login for all of them.
    for dataset in &datasets {
        let mut dataset = dataset.clone();
        dataset.catalog_password = org.catalog_password.clone();
        remove_dataset_storage(profile, &dataset, &mut report).await?;
    }
    let plan = profile.plan(&org.name);
    if profile.mode == Mode::Postgres
        && let (Some(maint), Some(database)) =
            (profile.maint_dsn.as_deref(), plan.tenant.as_deref())
    {
        crate::dispatcher::drop_tenant_database(maint, database).await?;
        report.removed.push(format!("database {database}"));
        // Its login goes with it (#1815): the role is the database's namesake.
        crate::dispatcher::drop_tenant_role(maint, database).await?;
        er_entities::tenant_catalog_role::delete::by_org(client, org_id)
            .await
            .map_err(|e| {
                format!(
                    "forget the tenant catalog role: {}",
                    crate::errfmt::chain(&e)
                )
            })?;
        report.removed.push(format!("role {database}"));
    }
    remove_path(&plan.dir, &mut report)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::parse_s3;

    #[test]
    fn s3_urls_split_and_a_bare_bucket_has_no_prefix() {
        assert_eq!(
            parse_s3("s3://lake/acme/web/"),
            Some(("lake".into(), "acme/web".into()))
        );
        assert_eq!(parse_s3("s3://lake"), Some(("lake".into(), String::new())));
        assert_eq!(parse_s3("/tmp/lake"), None);
        assert_eq!(parse_s3("s3:///x"), None);
    }
}
