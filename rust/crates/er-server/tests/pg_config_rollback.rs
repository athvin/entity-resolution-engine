//! #530: rolling back a bad config is republishing an earlier version. A
//! tenant publishes v1 and ingests, publishes a deliberately bad v2 (thresholds
//! so low that every blocked pair auto-merges), sees its results change, then
//! republishes v1 and gets v1's duplicate groups back exactly.
//!
//! This is the supported recovery path for a bad publish: there is no
//! snapshot restore without recompute (#530's decision), because a republish
//! is classified and rebuilt like any other publish and its run is the record.
//!
//! Gated on `ER_TEST_PG_DSN` + `DEDUPE_E2E_DUCKLAKE=1`; one `#[tokio::test]`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::provision::{Mode, Profile};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness::Harness;

const STARTER_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const LEXICON: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
}

async fn json_call(
    router: &axum::Router,
    method: &str,
    uri: &str,
    key: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body)
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 64 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The CSV fixture as JSON records, minus the test-truth `persona_id`.
fn records(source: &str) -> Vec<Value> {
    let mut reader =
        csv::Reader::from_path(fixture(&format!("base_10/base/{source}.csv"))).unwrap();
    let headers = reader.headers().unwrap().clone();
    reader
        .records()
        .map(|r| {
            let r = r.unwrap();
            let mut row = serde_json::Map::new();
            for (h, v) in headers.iter().zip(r.iter()) {
                if h != "persona_id" {
                    row.insert(h.to_string(), json!(v));
                }
            }
            Value::Object(row)
        })
        .collect()
}

#[tokio::test]
async fn republishing_an_earlier_version_restores_its_results() {
    let Some(db) = common::fresh_db("config_rollback").await else {
        return;
    };
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the rollback proof (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let root = std::env::temp_dir().join(format!("er_config_rollback_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let template = root.join("starter.yaml");
    std::fs::write(&template, STARTER_YAML).unwrap();
    let lexicon = root.join("lexicon.csv");
    std::fs::write(&lexicon, LEXICON).unwrap();
    let tf = root.join("model_test_v1.tf.csv");
    std::fs::copy(fixture("model_test_v1.tf.csv"), &tf).unwrap();
    let profile = Profile {
        mode: Mode::Local,
        root: root.clone(),
        config_template: template.clone(),
        account_config_template: None,
        maint_dsn: None,
        data_template: None,
        env_extra: serde_json::from_value(json!({
            "ER_DUCKDB_THREADS": "2",
            "ER_LEXICON_PATH": lexicon.to_string_lossy(),
            "ER_MODEL_PATH": fixture("model_test_v1.json").to_string_lossy(),
            "ER_TF_PATH": tf.to_string_lossy(),
            "ER_MODEL_VERSION": "v0001",
            "ER_TF_SNAPSHOT_ID": "01JWMDTFSNAP00000000000001",
        }))
        .unwrap(),
        account_env_extra: serde_json::Map::new(),
        engine_seed_dir: None,
    };
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone())
        .with_provision(Ok(Some(profile.clone()))));
    let mut harness = Harness::start_with_profile(&dsn, root.clone(), Ok(Some(profile))).await;

    let (status, created) = json_call(
        &router,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({"name": "acme"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let key = created["admin_key"].as_str().unwrap().to_owned();
    let org = pg::get_org(&client, "acme").await.unwrap().unwrap();
    let provision = created["job_id"].as_str().unwrap().to_owned();
    assert_eq!(
        harness
            .run_to_settlement(&client, &org.id, &provision)
            .await,
        "succeeded"
    );
    let base = "/v1/orgs/acme/datasets/default";

    // Settle every job the API handed back, asserting each succeeded.
    async fn settle(
        harness: &mut Harness,
        client: &tokio_postgres::Client,
        org_id: &str,
        ids: Vec<String>,
    ) {
        for id in ids {
            harness.run_to_settlement(client, org_id, &id).await;
            let job = pg::get_job(client, org_id, &id).await.unwrap().unwrap();
            assert_eq!(
                job.state, "succeeded",
                "{} {:?}",
                job.kind, job.error_detail
            );
        }
    }
    let job_ids = |v: &Value| -> Vec<String> {
        v["jobs_enqueued"]
            .as_array()
            .map(|a| a.iter().map(|x| x.as_str().unwrap().to_owned()).collect())
            .unwrap_or_default()
    };
    // Create a version from YAML and publish it; returns the version number.
    let publish = |yaml: String| {
        let router = router.clone();
        let key = key.clone();
        async move {
            let (status, version) = json_call(
                &router,
                "POST",
                &format!("{base}/config/versions"),
                &key,
                Some(json!({"yaml": yaml})),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{version}");
            let v = version["version"].as_i64().unwrap();
            let (status, published) = json_call(
                &router,
                "POST",
                &format!("{base}/config/versions/{v}/publish"),
                &key,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{published}");
            (v, published)
        }
    };
    // Every duplicate group's member set, across all pages.
    let groups = || {
        let router = router.clone();
        let key = key.clone();
        async move {
            let mut out: BTreeSet<BTreeSet<String>> = BTreeSet::new();
            let mut cursor: Option<String> = None;
            loop {
                let uri = match &cursor {
                    Some(c) => format!("{base}/duplicates?limit=100&cursor={c}"),
                    None => format!("{base}/duplicates?limit=100"),
                };
                let (status, page) = json_call(&router, "GET", &uri, &key, None).await;
                assert_eq!(status, StatusCode::OK, "{page}");
                for g in page["items"].as_array().unwrap() {
                    out.insert(
                        g["members"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|m| m.as_str().unwrap().to_owned())
                            .collect(),
                    );
                }
                match page["next_cursor"].as_str() {
                    Some(c) => cursor = Some(c.to_owned()),
                    None => break,
                }
            }
            out
        }
    };

    // --- v1: a good config, then the data ----------------------------------
    let good = STARTER_YAML.replace("priority_rank: 3", "priority_rank: 4");
    let (v1, published) = publish(good.clone()).await;
    settle(&mut harness, &client, &org.id, job_ids(&published)).await;
    let mut delivered = Vec::new();
    for source in ["crm", "billing", "webforms"] {
        let (status, pushed) = json_call(
            &router,
            "POST",
            &format!("{base}/records/ingest"),
            &key,
            Some(json!({"source": source, "records": records(source)})),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{source}: {pushed}");
        delivered.push(pushed["job"]["id"].as_str().unwrap().to_owned());
    }
    settle(&mut harness, &client, &org.id, delivered).await;
    let incremental = groups().await;
    // A full rebuild at v1 is the baseline a rollback is measured against:
    // republishing is itself a full rebuild, so this compares like with like.
    // Enqueued exactly as publish enqueues its rebuild (skip_ingest).
    let dataset = pg::get_dataset(&client, &org.id, "default")
        .await
        .unwrap()
        .unwrap();
    let full = pg::enqueue(
        &client,
        &org.id,
        Some(dataset.id.as_str()),
        "run_all_full",
        0,
        Some("baseline:v1"),
        Some(&json!({"skip_ingest": true})),
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    settle(&mut harness, &client, &org.id, vec![full.id]).await;
    let at_v1 = groups().await;
    assert!(!at_v1.is_empty(), "base_10 has duplicate personas");
    assert_eq!(
        incremental, at_v1,
        "the deliveries' incremental runs and a full rebuild agree at v1"
    );

    // --- v2: the bad publish ------------------------------------------------
    let bad = good
        .replace("auto_merge: 0.95", "auto_merge: 0.02")
        .replace("review_low: 0.60", "review_low: 0.01");
    assert_ne!(bad, good, "the bad config must differ");
    let (v2, published) = publish(bad).await;
    assert!(v2 > v1);
    let rebuild = job_ids(&published);
    assert!(
        !rebuild.is_empty(),
        "a threshold change queues a rebuild: {published}"
    );
    settle(&mut harness, &client, &org.id, rebuild).await;
    let at_v2 = groups().await;
    assert_ne!(at_v2, at_v1, "the bad publish visibly changed the results");

    // --- rollback: republish v1 ---------------------------------------------
    let (status, republished) = json_call(
        &router,
        "POST",
        &format!("{base}/config/versions/{v1}/publish"),
        &key,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "republishing an earlier version is accepted: {republished}"
    );
    let rebuild = job_ids(&republished);
    assert!(
        !rebuild.is_empty(),
        "the rollback is classified and rebuilt: {republished}"
    );
    settle(&mut harness, &client, &org.id, rebuild).await;
    let (status, active) = json_call(&router, "GET", &format!("{base}/config"), &key, None).await;
    assert_eq!(status, StatusCode::OK, "{active}");
    assert_eq!(
        active["version"].as_i64(),
        Some(v1),
        "v1 is active again: {active}"
    );
    assert_eq!(
        groups().await,
        at_v1,
        "the rollback restored v1's duplicate groups"
    );

    let _ = std::fs::remove_dir_all(&root);
}
