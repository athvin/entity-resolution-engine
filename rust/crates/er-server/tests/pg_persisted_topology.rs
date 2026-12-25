use std::sync::Arc;

use er_server::dags::{self, JobKind};
use er_server::executor::{Executor, ExecutorConfig};
use er_server::{dispatcher, pg};

use crate::common;
use crate::fake_pod_api::FakePodApi;

#[tokio::test]
async fn readiness_follows_the_persisted_rows_after_the_current_graph_changes() {
    let Some(db) = common::fresh_db("persisted_topology").await else {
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

    let tmp = std::env::temp_dir().join(format!("er_persisted_topology_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let (api, _frames) = FakePodApi::new("http://127.0.0.1:1".into(), tmp);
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
    let mut executor = Executor::connect(&dsn, Arc::new(api), cfg).await.unwrap();
    assert!(
        dispatcher::dispatch_once(&client, Some(&mut executor))
            .await
            .unwrap()
    );

    let current = dags::dag_for(JobKind::RunAllFull);
    client
        .query(
            "UPDATE jobs SET kind = 'run_all_full', structural_fingerprint = $1 WHERE id = $2",
            &[&current.structural_fingerprint, &queued.id],
        )
        .await
        .unwrap();
    executor.passes().await;

    let rows = er_entities::task_instance::read::by_job(&client, &org_id, &queued.id)
        .await
        .unwrap();
    let reconcile = rows
        .iter()
        .find(|row| row.task_id == "reconcile_schema")
        .unwrap();
    assert!(
        matches!(reconcile.state.as_str(), "scheduled" | "queued" | "running"),
        "the persisted first task should advance, got {}",
        reconcile.state
    );
    let maintain = rows.iter().find(|row| row.task_id == "maintain").unwrap();
    assert_eq!(
        maintain.state, "none",
        "the persisted downstream task must wait"
    );
}
