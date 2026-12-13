use std::sync::Arc;

use er_server::dags::{self, JobKind};
use er_server::executor::{Executor, ExecutorConfig};
use er_server::{dispatcher, pg};

use crate::common;
use crate::fake_pod_api::FakePodApi;

async fn executor(dsn: &str, org_id: &str) -> Executor {
    let tmp = std::env::temp_dir().join(format!("er_control_pin_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let (api, _frames) = FakePodApi::new("http://127.0.0.1:1".into(), tmp);
    let cfg = ExecutorConfig {
        ai_deployment: er_server::ai_review::Availability::default(),
        egress: er_server::urlguard::Egress::Guarded,
        profile: Ok(None),
        in_flight_cap: 2,
        template: er_k8s::manifest::REFERENCE_TEMPLATE.to_string(),
        class_templates: std::collections::BTreeMap::default(),
        digest_templates: std::collections::BTreeMap::default(),
        image_digest: Some("sha256:new-dispatcher".into()),
        runner_orgs: [org_id.to_string()].into_iter().collect(),
    };
    Executor::connect(dsn, Arc::new(api), cfg).await.unwrap()
}

#[tokio::test]
async fn control_graph_compatibility_and_resume_follow_planning_identity() {
    let Some(db) = common::fresh_db("control_pin").await else {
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
        "apply_approved",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let mut executor = executor(&dsn, &org_id).await;
    assert!(
        dispatcher::dispatch_once(&client, Some(&mut executor))
            .await
            .unwrap()
    );

    let other = dags::dag_for(JobKind::RunAllFull);
    client
        .query(
            "UPDATE jobs SET structural_fingerprint = $1 WHERE id = $2",
            &[&other.structural_fingerprint, &queued.id],
        )
        .await
        .unwrap();
    executor.passes().await;

    let original = er_entities::task_instance::read::by_job(&client, &org_id, &queued.id)
        .await
        .unwrap();
    assert_eq!(original.len(), 1);
    assert_eq!(original[0].state, "failed");
    assert_eq!(
        original[0].termination_reason.as_deref(),
        Some("build_skew")
    );
    let jobs = er_entities::job::read::list(&client, Some(&org_id), None, None, 10)
        .await
        .unwrap();
    let fresh = jobs.iter().find(|job| job.id != queued.id).unwrap();
    assert_eq!(fresh.kind, "apply_approved");
    assert_eq!(fresh.state, "queued");
    assert_eq!(fresh.params, queued.params);
    resume_creates_a_new_planning_job().await;
}

async fn resume_creates_a_new_planning_job() {
    let Some(db) = common::fresh_db("resume_pin").await else {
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
        "apply_approved",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let dag = dags::dag_for(JobKind::ApplyApproved);
    client
        .query(
            "UPDATE jobs SET state = 'failed', structural_fingerprint = $1 WHERE id = $2",
            &[&dag.structural_fingerprint, &queued.id],
        )
        .await
        .unwrap();
    let replacement = pg::resume_job(&client, &org_id, &queued.id)
        .await
        .unwrap()
        .unwrap();

    let original = pg::get_job(&client, &org_id, &queued.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(original.state, "failed");
    let jobs = er_entities::job::read::list(&client, Some(&org_id), None, None, 10)
        .await
        .unwrap();
    let fresh = jobs.iter().find(|job| job.id != queued.id).unwrap();
    assert_eq!(fresh.id, replacement);
    assert_eq!(fresh.state, "queued");
    assert_eq!(fresh.params, queued.params);
    assert_eq!(fresh.structural_fingerprint, None);
}
