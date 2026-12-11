//! Transaction boundary shared by the cookie and customer API handlers.

use axum::extract::Multipart;
use axum::http::StatusCode;
use axum::response::Response;
use er_entities::source_activation as receipts;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;
use tokio_postgres::Client;

use super::sample::{Sample, receive};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::{AppState, Principal, delivery, detail_err, pg, pg_err, publication};

fn invalid(message: &str) -> Response {
    detail_err(StatusCode::UNPROCESSABLE_ENTITY, message)
}

async fn status(
    client: &Client,
    org_id: &str,
    dataset_id: &str,
    id: &str,
) -> Result<receipts::read::ByIdRow, Box<Response>> {
    receipts::read::by_id(client, org_id, dataset_id, id)
        .await
        .map_err(pg_err)?
        .into_iter()
        .next()
        .ok_or_else(|| {
            Box::new(detail_err(
                StatusCode::NOT_FOUND,
                "source activation not found",
            ))
        })
}

pub(crate) async fn inspect(
    state: AppState,
    org: String,
    ds: String,
    id: String,
) -> Result<receipts::read::ByIdRow, Box<Response>> {
    let client = crate::connect_pg(
        state
            .dsn
            .as_deref()
            .ok_or_else(|| Box::new(crate::config_registry_unavailable()))?,
    )
    .await?;
    let org = crate::org_or_404(&client, &org).await?;
    let ds = crate::dataset_or_404(&client, &org, &ds).await?;
    status(&client, &org.id, &ds.id, &id).await
}

pub(crate) struct BrowserRequest<'a> {
    pub(crate) receipt_owner: Option<String>,
    pub(crate) audit: Option<&'a ImpersonatedMutation>,
}

pub(crate) async fn submit(
    principal: Principal,
    state: AppState,
    org: String,
    ds: String,
    key: String,
    browser: Option<BrowserRequest<'_>>,
    parts: Multipart,
) -> Result<(receipts::read::ByIdRow, bool), Box<Response>> {
    let request = RequestScope {
        owner: browser
            .as_ref()
            .and_then(|browser| browser.receipt_owner.as_deref())
            .unwrap_or(&principal.actor),
        key_hash: pg::hash_secret(&key),
        audit: browser.as_ref().and_then(|browser| browser.audit),
    };
    let mut client = crate::connect_pg(
        state
            .dsn
            .as_deref()
            .ok_or_else(|| Box::new(crate::config_registry_unavailable()))?,
    )
    .await?;
    let org = crate::org_or_404(&client, &org).await?;
    let dataset = crate::dataset_or_404(&client, &org, &ds).await?;
    let previous = receipts::read::by_request(
        &client,
        &org.id,
        &dataset.id,
        request.owner,
        &request.key_hash,
    )
    .await
    .map_err(pg_err)?;
    if previous.is_empty() {
        check_active(&org, &dataset)?;
        if let Some(response) = crate::allowance_refusal(&client, &org).await {
            return Err(Box::new(response));
        }
    }
    let root = dataset.drop_root.as_deref().ok_or_else(|| {
        Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "dataset has no delivery directory",
        ))
    })?;
    tokio::fs::create_dir_all(root).await.map_err(|_| {
        Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "cannot stage the sample",
        ))
    })?;
    let sample = receive(parts, Path::new(root), state.max_import_bytes).await?;
    // Parse the staged CSV before taking the dataset write lock. Check the result
    // after looking up the receipt so a changed payload still gets a conflict.
    let (sample, validation) = er_obs::spawn_blocking_in_span(move || {
        let validation = validate_sample(&sample.path, &sample.review);
        (sample, validation)
    })
    .await
    .map_err(|_| detail_err(StatusCode::SERVICE_UNAVAILABLE, "cannot read the sample"))?;
    accept(
        &mut client,
        &principal,
        &org,
        &dataset,
        &request,
        sample,
        validation,
    )
    .await
}

fn check_active(org: &pg::OrgDetail, dataset: &pg::DatasetDetail) -> Result<(), Box<Response>> {
    if org.state != "active" || dataset.state != "active" {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            "source activation requires an active workspace and dataset",
        )));
    }
    Ok(())
}

struct RequestScope<'a> {
    owner: &'a str,
    key_hash: String,
    audit: Option<&'a ImpersonatedMutation>,
}

async fn accept(
    client: &mut Client,
    principal: &Principal,
    org: &pg::OrgDetail,
    dataset: &pg::DatasetDetail,
    request: &RequestScope<'_>,
    sample: Sample,
    validation: Result<(), String>,
) -> Result<(receipts::read::ByIdRow, bool), Box<Response>> {
    let request_hash = pg::hash_secret(
        &serde_json::to_string(&(&sample.review, &sample.sha256)).expect("source fields serialize"),
    );
    pg::set_actor(client, &principal.actor)
        .await
        .map_err(pg_err)?;
    let tx = client.transaction().await.map_err(pg_err)?;
    er_entities::dataset::read::lock_for_source_draft(&tx, &dataset.id)
        .await
        .map_err(pg_err)?;
    let org = crate::org_or_404(tx.client(), &org.name).await?;
    let dataset = crate::dataset_or_404(tx.client(), &org, &dataset.name).await?;
    if let Some(first) =
        receipts::read::by_request(&tx, &org.id, &dataset.id, request.owner, &request.key_hash)
            .await
            .map_err(pg_err)?
            .into_iter()
            .next()
    {
        if first.request_hash != request_hash {
            return Err(Box::new(detail_err(
                StatusCode::CONFLICT,
                "Idempotency-Key already names a different source activation",
            )));
        }
        let response = status(tx.client(), &org.id, &dataset.id, &first.id).await?;
        if let Some(audit) = request.audit {
            audit.record(&tx).await.map_err(pg_err)?;
            tx.commit().await.map_err(pg_err)?;
        }
        return Ok((response, true));
    }
    check_active(&org, &dataset)?;
    if dataset.active_config_version != Some(sample.review.base_version) {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            "The active configuration changed. Reload it before activating this source.",
        )));
    }
    validation.map_err(|msg| invalid(&msg))?;
    let (_, version, _) = crate::source_draft::persist_in_transaction(
        &tx,
        principal,
        &org.id,
        &dataset.id,
        &sample.review,
    )
    .await
    .map_err(|e| Box::new(crate::source_draft_error(e)))?;
    let review = crate::review_publication(&tx, &org, &dataset, version, principal.role).await?;
    let source = sample.review.name.as_str();
    let spec = review
        .config
        .sources
        .get(source)
        .ok_or_else(|| invalid("reviewed source is missing"))?;
    let root = dataset.drop_root.as_deref().ok_or_else(|| {
        Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "dataset has no delivery directory",
        ))
    })?;
    if let Some(response) = crate::staged_delivery_refusal(
        tx.client(),
        &org,
        &dataset,
        source,
        spec,
        sample
            .path
            .to_str()
            .ok_or_else(|| invalid("invalid staging path"))?,
    )
    .await
    {
        return Err(Box::new(response));
    }
    // Recovery before a database commit reuses the same files for these bytes.
    let identity =
        serde_json::to_vec(&(&dataset.id, request.owner, &request.key_hash, &request_hash))
            .expect("strings serialize");
    let digest = Sha256::digest(identity);
    let delivery_id =
        uuid::Builder::from_custom_bytes(digest[..16].try_into().expect("SHA-256 has 32 bytes"))
            .into_uuid()
            .to_string();
    let source_name = source.to_owned();
    let spec = spec.clone();
    let dir = Path::new(root).to_owned();
    let id = delivery_id.clone();
    let dataset_id = dataset.id.clone();
    let pin = er_obs::spawn_blocking_in_span(move || {
        // The dataset lock serializes acceptance and a replay. Replacing a
        // leftover part after a crash is safe because the id includes the digest.
        let part = dir.join(format!(".{source_name}.{id}.csv.part"));
        sample
            .path
            .persist(part)
            .map_err(|e| delivery::DeliveryError::Io(e.error))?;
        delivery::publish(&dir, &dataset_id, &source_name, &id, &spec)
    })
    .await
    .map_err(|_| {
        Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "cannot stage the delivery",
        ))
    })?
    .map_err(|error| {
        tracing::warn!(error = %crate::errfmt::chain(&error), "source sample publication failed");
        Box::new(detail_err(
            StatusCode::SERVICE_UNAVAILABLE,
            "cannot publish the sample",
        ))
    })?;
    let published = publication::Publication {
        org: &org,
        dataset: &dataset,
        version,
        tier: review.tier,
        is_default: review.is_default,
        event: &review.event,
        cadence: &review.config.correction_pass.cadence,
    };
    let jobs = published.record(&tx, principal).await.map_err(pg_err)?;
    let job = pg::enqueue(
        &tx,
        &org.id,
        Some(&dataset.id),
        "run_all_incremental",
        0,
        Some(&format!("delivery:{delivery_id}")),
        Some(&pin.params()),
        principal.provenance(),
    )
    .await
    .map_err(pg_err)?;
    publication::order_job(
        &tx,
        &org.id,
        &dataset.id,
        &job.id,
        jobs.train.is_some() || jobs.rebuild.is_some(),
    )
    .await
    .map_err(pg_err)?;
    let config = er_entities::config_version::read::by_version(&tx, &dataset.id, version)
        .await
        .map_err(pg_err)?
        .into_iter()
        .next()
        .ok_or_else(|| invalid("reviewed configuration missing"))?;
    let id = er_ids::new_v7();
    receipts::create::record(
        &tx,
        &id,
        &org.id,
        &dataset.id,
        source,
        sample.review.base_version,
        &config.id,
        &request.key_hash,
        &request_hash,
        &delivery_id,
        jobs.train.as_deref(),
        jobs.rebuild.as_deref(),
        &job.id,
        request.owner,
    )
    .await
    .map_err(pg_err)?;
    let event = json!({"source":source, "delivery_id":delivery_id, "bytes":pin.bytes, "job_id":job.id, "activation_id":id});
    pg::audit(
        tx.client(),
        &principal.actor,
        Some(&org.name),
        Some(&dataset.name),
        "import.upload",
        &event,
    )
    .await
    .map_err(pg_err)?;
    crate::webhook::emit(
        tx.client(),
        &org.id,
        Some(&dataset.id),
        &org.name,
        "import.received",
        &event,
    )
    .await
    .map_err(pg_err)?;
    let event = json!({"version":version, "tier":review.tier, "changed_blocks":review.changed,
        "jobs_enqueued":jobs.into_ids(), "published_by":principal.actor,"activation_id":id});
    pg::audit(
        tx.client(),
        &principal.actor,
        Some(&org.name),
        Some(&dataset.name),
        "config.publish",
        &event,
    )
    .await
    .map_err(pg_err)?;
    crate::webhook::emit(
        tx.client(),
        &org.id,
        Some(&dataset.id),
        &org.name,
        "config.published",
        &event,
    )
    .await
    .map_err(pg_err)?;
    let response = status(tx.client(), &org.id, &dataset.id, &id).await?;
    if let Some(audit) = request.audit {
        audit.record(&tx).await.map_err(pg_err)?;
    }
    tx.commit().await.map_err(pg_err)?;
    if let Err(error) = super::project_active(client, &dataset.id, &id).await {
        tracing::warn!(er.dataset_id=%dataset.id,error=%error,"dispatcher will retry the shared configuration refresh");
    }
    Ok((response, false))
}

/// Check the whole CSV structure and the same 200-row record-key preview used
/// in the browser. Temporary memory for repeated keys is bounded by that preview.
fn validate_sample(path: &Path, review: &crate::SourceDraftIn) -> Result<(), String> {
    let mut reader = csv::Reader::from_path(path).map_err(|_| "cannot open the staged CSV")?;
    let headers = reader.headers().map_err(|_| "invalid CSV header")?;
    let names: std::collections::HashSet<_> = headers.iter().collect();
    if names.len() != headers.len() {
        return Err("CSV column names must be unique.".into());
    }
    let key = headers
        .iter()
        .position(|name| name == review.record_id_column)
        .ok_or_else(|| {
            format!(
                "The sample must have one column named {}.",
                review.record_id_column
            )
        })?;
    for column in std::iter::once(&review.updated_at_column)
        .chain(review.mappings.iter().map(|mapping| &mapping.column))
    {
        if !names.contains(column.as_str()) {
            return Err(format!("The sample must have one column named {column}."));
        }
    }
    let mut record = csv::StringRecord::new();
    let mut rows = 0;
    let mut seen = std::collections::HashSet::new();
    while reader
        .read_record(&mut record)
        .map_err(|_| "invalid CSV record")?
    {
        if rows < 200 {
            let id = record.get(key).unwrap_or_default().trim();
            if id.is_empty() {
                return Err("The record ID is empty in the sampled rows.".into());
            }
            if !seen.insert(id.to_owned()) {
                return Err("The record ID repeats in the sampled rows.".into());
            }
        }
        rows += 1;
    }
    if rows == 0 {
        return Err("The sample needs a data row.".into());
    }
    Ok(())
}
