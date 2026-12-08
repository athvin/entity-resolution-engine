//! Persist a configuration publication and all work its change tier requires.
//! Callers own the transaction so a source activation can include its delivery.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use er_config::{Config, load_config_str};
use serde_json::json;
use tokio_postgres::Transaction;

use super::{
    Principal, Role, config_grain_findings, config_invalid, config_preflight,
    config_version_missing, detail_err, grain_problem, pg, pg_err,
};

pub(super) struct Reviewed {
    pub yaml: String,
    pub config: Config,
    pub tier: Option<&'static str>,
    pub changed: Vec<String>,
    pub is_default: bool,
    pub event: String,
}

/// Review the actual version under the dataset lock. Ordinary publication and
/// source activation must classify a change against the same predecessor.
pub(super) async fn review(
    tx: &Transaction<'_>,
    org: &pg::OrgDetail,
    dataset: &pg::DatasetDetail,
    version: i64,
    role: Role,
) -> Result<Reviewed, Box<Response>> {
    let client = tx.client();
    let db = |error| Box::new(pg_err(error));
    let detail = pg::get_config_version(client, &dataset.id, version)
        .await
        .map_err(db)?
        .ok_or_else(|| {
            Box::new(config_version_missing(&org.name, &version.to_string()).into_response())
        })?;
    let config = load_config_str(&detail.yaml)
        .map_err(|error| Box::new(config_invalid(&error).into_response()))?;
    let preflight = config_preflight(client, dataset, &config, role)
        .await
        .map_err(db)?;
    let invalid = |problems: &[String]| {
        Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "the config cannot be published as written: {}",
                problems.join("; ")
            ),
        ))
    };
    if !preflight.reference_problems.is_empty() {
        return Err(invalid(&preflight.reference_problems));
    }
    if let Some(problem) = preflight.model_problem {
        return Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            problem,
        )));
    }
    if !preflight.operator_only.is_empty() {
        return Err(Box::new(detail_err(
            StatusCode::FORBIDDEN,
            format!(
                "blocks {:?} are operator-only; publish refused",
                preflight.operator_only
            ),
        )));
    }
    let blocking: Vec<_> = config_grain_findings(dataset, &config, &detail.yaml)
        .await
        .iter()
        .filter(|finding| finding.blocking)
        .map(grain_problem)
        .collect();
    if !blocking.is_empty() {
        return Err(invalid(&blocking));
    }
    if org.state != "active" {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            format!("org '{}' is not active", org.name),
        )));
    }
    if dataset.state != "active" {
        return Err(Box::new(detail_err(
            StatusCode::CONFLICT,
            format!(
                "dataset '{}' is {}; only an active dataset publishes",
                dataset.name, dataset.state
            ),
        )));
    }
    // Include the predecessor's publish time, so rolling back and publishing
    // again creates new work even when both version numbers have appeared before.
    let event = match dataset.active_config_version {
        Some(prior) => {
            let stamp = pg::get_config_version(client, &dataset.id, prior)
                .await
                .map_err(db)?
                .and_then(|row| row.published_at)
                .unwrap_or_default();
            format!("{version}:from:{prior}@{stamp}")
        }
        None => format!("{version}:from:none"),
    };
    Ok(Reviewed {
        yaml: detail.yaml,
        config,
        tier: preflight.tier,
        changed: preflight.changed,
        is_default: preflight.is_default,
        event,
    })
}

pub(super) struct Publication<'a> {
    pub org: &'a pg::OrgDetail,
    pub dataset: &'a pg::DatasetDetail,
    pub version: i64,
    pub tier: Option<&'a str>,
    pub is_default: bool,
    pub event: &'a str,
    pub cadence: &'a str,
}

pub(super) struct Jobs {
    pub train: Option<String>,
    pub rebuild: Option<String>,
}

impl Jobs {
    pub fn into_ids(self) -> Vec<String> {
        self.train.into_iter().chain(self.rebuild).collect()
    }
}

/// Every caller holds the dataset row lock, so no publication can insert a job
/// between a training job, its rebuild, and the sample they prepare.
pub(super) async fn order_job(
    tx: &Transaction<'_>,
    org: &str,
    dataset: &str,
    job: &str,
    require_success: bool,
) -> Result<(), tokio_postgres::Error> {
    let prior = er_entities::config_job_order::update::release_tail(tx, org, dataset)
        .await?
        .into_iter()
        .next()
        .map(|row| row.job_id);
    er_entities::config_job_order::create::append(
        tx,
        &er_ids::new_v7(),
        job,
        org,
        dataset,
        prior.as_deref(),
        require_success,
    )
    .await?;
    Ok(())
}

impl Publication<'_> {
    pub async fn record(
        &self,
        tx: &Transaction<'_>,
        principal: &Principal,
    ) -> Result<Jobs, tokio_postgres::Error> {
        let ds = self.dataset.id.as_str();
        pg::publish_config_version(
            tx,
            &self.org.name,
            ds,
            self.version,
            self.tier,
            self.is_default,
        )
        .await?;
        pg::ensure_correction_schedule(tx, &self.org.id, Some(ds), self.cadence).await?;
        let train = if self.tier == Some("C") {
            let key = format!("publish:{ds}:{}:train", self.event);
            let job = pg::enqueue(
                tx,
                &self.org.id,
                Some(ds),
                "train",
                0,
                Some(&key),
                None,
                principal.provenance(),
            )
            .await?;
            order_job(tx, &self.org.id, ds, &job.id, false).await?;
            Some(job.id)
        } else {
            None
        };
        let rebuild = if matches!(self.tier, Some("A" | "B" | "C")) {
            let key = format!("publish:{ds}:{}:rebuild", self.event);
            let params = json!({ "skip_ingest": true });
            let job = pg::enqueue(
                tx,
                &self.org.id,
                Some(ds),
                "run_all_full",
                0,
                Some(&key),
                Some(&params),
                principal.provenance(),
            )
            .await?;
            order_job(tx, &self.org.id, ds, &job.id, train.is_some()).await?;
            Some(job.id)
        } else {
            None
        };
        Ok(Jobs { train, rebuild })
    }
}
