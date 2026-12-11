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

const YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const TOKEN: &str = "fixture-work-order-token";

async fn config_path(router: &Router, attempt: &str) -> PathBuf {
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

async fn launch_init(client: &mut tokio_postgres::Client, job_id: &str) -> String {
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

async fn settle_fixture_job(client: &tokio_postgres::Client, job_id: &str, attempt: &str) {
    let started = er_entities::task_instance::update::start(
        client,
        None,
        "fixture-pod",
        None,
        None,
        attempt,
        "fixture-job",
    )
    .await
    .unwrap();
    assert_eq!(started.len(), 1);
    let finished = er_entities::task_instance::update::finish(
        client,
        false,
        "done",
        None,
        None,
        None,
        None,
        Some(0),
        attempt,
        "fixture-pod",
    )
    .await
    .unwrap();
    assert_eq!(finished.len(), 1);
    pg::mark(client, job_id, "succeeded").await.unwrap();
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

async fn submit(
    router: &Router,
    uri: &str,
    key: &str,
    intent: &str,
    body: &Value,
    status: StatusCode,
) -> Value {
    let response = router
        .clone()
        .oneshot(
            Request::post(uri)
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .header("idempotency-key", intent)
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let got = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(got, status, "{}", String::from_utf8_lossy(&bytes));
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn ordinary_jobs_use_the_publication_their_requests_accepted() {
    let Some(db) = common::fresh_db("ordinary_work_order").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let shared = root.path().join("latest.yaml");
    let shared_path = shared.to_str().unwrap();
    let drop_dir = root.path().join("deliveries");
    let drop_root = drop_dir.to_str().unwrap();
    pg::ensure_org(&client, "acme", shared_path).await.unwrap();
    let org = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let dataset = common::default_dataset(&client, "acme").await;
    client
        .execute(
            "UPDATE public.datasets SET state = 'active', drop_root = $2, env = $3 WHERE id = $1",
            &[&dataset, &drop_root, &json!({"ER_CONFIG_PATH":shared_path})],
        )
        .await
        .unwrap();
    let config_hash =
        |yaml: &str| er_config::config_hash(&er_config::load_config_str(yaml).unwrap());
    let later = YAML.replace("auto_merge: 0.95", "auto_merge: 0.96");
    assert_ne!(config_hash(YAML), config_hash(&later));
    let first = pg::create_config_version(
        &client,
        &org,
        Some(&dataset),
        YAML,
        &config_hash(YAML),
        "fixture",
    )
    .await
    .unwrap();
    pg::publish_config_version(&client, "acme", &dataset, first, None, true)
        .await
        .unwrap();
    std::fs::write(&shared, YAML).unwrap();

    let api = |write_pins| {
        er_server::app(
            AppState::with_pg("fixture-operator".into(), db.dsn().to_owned())
                .with_accepted_config_pin_writes(write_pins),
        )
    };
    let scoped = submit(
        &api(true),
        "/v1/orgs/acme/api-keys",
        "fixture-operator",
        "fixture-key",
        &json!({"role":"steward"}),
        StatusCode::CREATED,
    )
    .await;
    let key = scoped["key"].as_str().unwrap();
    let jobs = "/v1/orgs/acme/datasets/default/jobs";
    let records = "/v1/orgs/acme/datasets/default/records:ingest";
    let opts = json!({"kind":"run_all_incremental","params":{"skip_ingest":true}});
    let data = json!({"source":"crm","records":[{"crm_id":"example","first_name":"Synthetic"}]});
    let manual = submit(
        &api(true),
        jobs,
        key,
        "same-manual",
        &opts,
        StatusCode::ACCEPTED,
    )
    .await;
    let delivery = submit(
        &api(true),
        records,
        key,
        "same-delivery",
        &data,
        StatusCode::ACCEPTED,
    )
    .await;
    let legacy = submit(
        &api(false),
        jobs,
        key,
        "legacy",
        &opts,
        StatusCode::ACCEPTED,
    )
    .await;
    assert!(legacy["params"].get("accepted_config_version").is_none());
    let later_version = pg::create_config_version(
        &client,
        &org,
        Some(&dataset),
        &later,
        &config_hash(&later),
        "fixture",
    )
    .await
    .unwrap();
    pg::publish_config_version(&client, "acme", &dataset, later_version, None, true)
        .await
        .unwrap();
    std::fs::write(&shared, &later).unwrap();

    let retry = submit(
        &api(true),
        jobs,
        key,
        "same-manual",
        &opts,
        StatusCode::ACCEPTED,
    )
    .await;
    assert_eq!(retry["id"], manual["id"]);
    let retry = submit(
        &api(true),
        records,
        key,
        "same-delivery",
        &data,
        StatusCode::ACCEPTED,
    )
    .await;
    assert_eq!(retry["delivery_id"], delivery["delivery_id"]);
    assert_eq!(retry["job"]["id"], delivery["job"]["id"]);
    for queued in [&manual, &delivery["job"]] {
        let id = queued["id"].as_str().unwrap();
        let attempt = launch_init(&mut client, id).await;
        let pinned = config_path(&api(false), &attempt).await;
        assert_ne!(pinned, shared);
        assert_eq!(
            config_hash(&std::fs::read_to_string(&pinned).unwrap()),
            config_hash(YAML)
        );
        std::fs::remove_file(&pinned).unwrap();
        assert_eq!(config_path(&api(false), &attempt).await, pinned);
        assert_eq!(std::fs::read_to_string(&pinned).unwrap(), YAML);
        settle_fixture_job(&client, id, &attempt).await;
    }
    let legacy_id = legacy["id"].as_str().unwrap();
    let attempt = launch_init(&mut client, legacy_id).await;
    assert_eq!(config_path(&api(false), &attempt).await, shared);
    settle_fixture_job(&client, legacy_id, &attempt).await;

    // Manual run preparation must also work for a lake registered with a
    // published configuration but no drop directory.
    client
        .execute(
            "UPDATE public.datasets SET drop_root = NULL WHERE id = $1",
            &[&dataset],
        )
        .await
        .unwrap();
    let fresh = submit(&api(true), jobs, key, "fresh", &opts, StatusCode::ACCEPTED).await;
    let fresh_id = fresh["id"].as_str().unwrap();
    let attempt = launch_init(&mut client, fresh_id).await;
    let pinned = config_path(&api(false), &attempt).await;
    assert_ne!(pinned, shared);
    assert_eq!(std::fs::read_to_string(pinned).unwrap(), later);
}
