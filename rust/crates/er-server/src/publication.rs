//! Persist a configuration publication and all work its change tier requires.
//! Callers own the transaction so a source activation can include its delivery.

use er_config::Config;
use serde_json::json;
use tokio_postgres::Transaction;

use super::{Principal, pg};

pub(super) struct Reviewed {
    pub yaml: String,
    pub config: Config,
    pub tier: Option<&'static str>,
    pub changed: Vec<String>,
    pub is_default: bool,
    pub event: String,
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
