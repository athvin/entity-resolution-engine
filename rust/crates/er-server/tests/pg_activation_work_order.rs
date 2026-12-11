//! A rollback can switch the API serving pod work orders while the original
//! job is queued. Exercise that API without the source acceptance handler.

use std::path::PathBuf;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use er_server::dags::{self, JobKind};
use er_server::{AppState, pg, taskpg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

pub(super) const YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const TOKEN: &str = "fixture-work-order-token";

pub(super) async fn config_path(router: &Router, attempt: &str) -> PathBuf {
    let response = router
        .clone()
        .oneshot(
            Request::get(format!("/v1/internal/attempts/{attempt}"))
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let order: Value = serde_json::from_slice(&body).unwrap();
    PathBuf::from(order["lake_env"]["ER_CONFIG_PATH"].as_str().unwrap())
}

pub(super) async fn launch_init(client: &mut tokio_postgres::Client, job_id: &str) -> String {
    let claimed = pg::claim(client, 1).await.unwrap().unwrap();
    assert_eq!(claimed.id, job_id);
    let dag = dags::dag_for(JobKind::RunAllIncremental);
    taskpg::plan(client, &claimed, &dag, "epoch", None)
        .await
        .unwrap()
        .unwrap();
    let attempt = taskpg::attempt_id(job_id, "init", 1);
    er_entities::task_instance::update::mark_scheduled(
        client,
        &json!({"pins": [], "params": {}}),
        &attempt,
        0,
    )
    .await
    .unwrap();
    let launched = taskpg::claim_launch(
        client,
        "epoch",
        Some("fixture-job"),
        Some(&pg::hash_secret(TOKEN)),
        1,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(launched.id, attempt);
    attempt
}

#[tokio::test]
async fn work_orders_keep_the_accepted_configuration_across_an_api_restart() {
    let Some(db) = common::fresh_db("activation_work_order").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let shared = root.path().join("active.yaml");
    let shared_path = shared.to_str().unwrap();
    pg::ensure_org(&client, "acme", shared_path).await.unwrap();
    let org = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let dataset = common::default_dataset(&client, "acme").await;
    client
        .execute(
            "UPDATE public.datasets SET drop_root = $2, env = $3 WHERE id = $1",
            &[
                &dataset,
                &root.path().to_str().unwrap(),
                &json!({"ER_CONFIG_PATH": shared_path}),
            ],
        )
        .await
        .unwrap();
    let later = YAML.replace("auto_merge: 0.95", "auto_merge: 0.96");
    assert_ne!(later, YAML);
    for text in [YAML, later.as_str()] {
        let hash = er_config::config_hash(&er_config::load_config_str(text).unwrap());
        let version =
            pg::create_config_version(&client, &org, Some(&dataset), text, &hash, "fixture")
                .await
                .unwrap();
        pg::publish_config_version(&client, "acme", &dataset, version, None, true)
            .await
            .unwrap();
    }
    std::fs::write(&shared, &later).unwrap();
    let job = pg::enqueue(
        &client,
        &org,
        Some(&dataset),
        "run_all_incremental",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let attempt = launch_init(&mut client, &job.id).await;
    let api = || {
        er_server::app(AppState::with_pg(
            "fixture-operator".into(),
            db.dsn().to_owned(),
        ))
    };
    // An ordinary job still receives the current dataset configuration.
    assert_eq!(config_path(&api(), &attempt).await, shared);
    // Seed exactly the receipt a later release can write. Its immutable
    // version predates the current threshold and is sufficient for recovery.
    let versions = er_entities::config_version::read::by_version(&client, &dataset, 1)
        .await
        .unwrap();
    er_entities::source_activation::create::record(
        &client,
        &er_ids::new_v7(),
        &org,
        &dataset,
        "feed",
        0,
        &versions[0].id,
        &pg::hash_secret("request-key"),
        &pg::hash_secret("payload"),
        "fixture-delivery",
        None,
        None,
        &job.id,
        "fixture",
    )
    .await
    .unwrap();
    let pinned = config_path(&api(), &attempt).await;
    assert_ne!(pinned, shared);
    assert_eq!(std::fs::read_to_string(&pinned).unwrap(), YAML);
    std::fs::remove_file(&pinned).unwrap();
    assert_eq!(config_path(&api(), &attempt).await, pinned);
    assert_eq!(std::fs::read_to_string(pinned).unwrap(), YAML);
    assert_eq!(std::fs::read_to_string(shared).unwrap(), later);
}
