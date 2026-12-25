use std::sync::Arc;

use er_k8s::{PodApi, WatchFrame};
use er_server::executor::{Executor, ExecutorConfig};
use er_server::{dispatcher, pg};

use crate::common;
use crate::executor_harness::pump;
use crate::fake_pod_api::{FakePodApi, Script};

#[tokio::test]
async fn a_foreign_fingerprint_is_adopted_and_the_attempt_succeeds() {
    let Some(db) = common::fresh_db("foreign_adoption").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/tmp/acme.yaml")
        .await
        .unwrap();
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let queued = pg::enqueue(
        &client,
        &org_id,
        None,
        "lake_maintain",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();

    let tmp = std::env::temp_dir().join(format!("er_foreign_adoption_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let (api, mut frames) = FakePodApi::new("http://127.0.0.1:1".into(), tmp);
    let api = Arc::new(api);
    let cfg = ExecutorConfig {
        ai_deployment: er_server::ai_review::Availability::default(),
        egress: er_server::urlguard::Egress::Guarded,
        profile: Ok(None),
        in_flight_cap: 2,
        template: er_k8s::manifest::REFERENCE_TEMPLATE.to_string(),
        class_templates: std::collections::BTreeMap::default(),
        runner_orgs: [org_id.clone()].into_iter().collect(),
        digest_templates: std::collections::BTreeMap::default(),
        image_digest: Some("sha256:new-dispatcher".into()),
    };
    let mut executor = Executor::connect(&dsn, api.clone(), cfg).await.unwrap();
    assert!(
        dispatcher::dispatch_once(&client, Some(&mut executor))
            .await
            .unwrap()
    );
    let planned = er_entities::task_instance::read::by_job(&client, &org_id, &queued.id)
        .await
        .unwrap();
    let first = planned
        .iter()
        .find(|row| row.task_id == "reconcile_schema")
        .unwrap();
    api.script(&first.id, Script::Hold);
    pump(&mut executor, &mut frames).await;

    let launched = er_entities::task_instance::read::retry_lineage(&client, &first.id)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let job_name = launched.k8s_job_name.clone().unwrap();
    let started = er_entities::task_instance::update::start(
        &client,
        Some(&format!("{job_name}-pod")),
        "fake-uid-0",
        Some("fake-node"),
        Some("sha256:new-dispatcher"),
        &first.id,
        &job_name,
    )
    .await
    .unwrap();
    assert_eq!(started.len(), 1);
    api.foreign_fingerprint(&job_name);
    executor.apply_frame(WatchFrame::Resync).await;

    let adopted = api.get_job(&job_name).await.unwrap();
    assert!(
        adopted.is_some(),
        "a foreign fingerprint must not tombstone the running Job"
    );
    let adopted = adopted.unwrap();
    assert!(!adopted.deletion_timestamp);
    assert_eq!(
        adopted
            .labels
            .get(er_k8s::manifest::OWNER_LABEL)
            .cloned()
            .unwrap(),
        launched.owner_epoch.unwrap()
    );

    executor.apply_frame(api.succeed(&job_name)).await;
    let finished = er_entities::task_instance::read::retry_lineage(&client, &first.id)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(finished.state, "succeeded");
    assert_ne!(finished.termination_reason.as_deref(), Some("build_skew"));
}
