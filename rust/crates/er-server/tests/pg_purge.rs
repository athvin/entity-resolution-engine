//! #544: deleting a dataset and purging an org through the API. A dataset
//! `DELETE` 404s it at once and a `dataset_purge` job removes its lake, data
//! and files after the grace period; an org `DELETE` (operator only) revokes
//! every key at once and an `org_purge` job removes the org's workspace. Both
//! write an audit row. The grace period is zero here; one dataset is deleted
//! under the real default to prove the job waits.
//!
//! Gated on `ER_TEST_PG_DSN` + `DEDUPE_E2E_DUCKLAKE=1`; one `#[tokio::test]`.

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
async fn a_deleted_dataset_and_a_purged_org_lose_their_data() {
    let Some(db) = common::fresh_db("purge").await else {
        return;
    };
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the purge proof (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let root = std::env::temp_dir().join(format!("er_purge_{}", std::process::id()));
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
    let state = AppState::with_pg("op-secret".to_string(), dsn.clone())
        .with_provision(Ok(Some(profile.clone())));
    let router = app(state.clone().with_purge_grace_seconds(0));
    let patient = app(state); // the default grace period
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

    async fn settle(
        harness: &mut Harness,
        client: &tokio_postgres::Client,
        org_id: &str,
        id: &str,
    ) {
        harness.run_to_settlement(client, org_id, id).await;
        let job = pg::get_job(client, org_id, id).await.unwrap().unwrap();
        assert_eq!(
            job.state, "succeeded",
            "{} {:?}",
            job.kind, job.error_detail
        );
    }
    let make_dataset = |name: &'static str| {
        let router = router.clone();
        let key = key.clone();
        async move {
            let (status, provisioning) = json_call(
                &router,
                "POST",
                "/v1/orgs/acme/datasets",
                &key,
                Some(json!({"name": name, "entity_type": "person"})),
            )
            .await;
            assert_eq!(status, StatusCode::ACCEPTED, "{provisioning}");
            provisioning["job_id"].as_str().unwrap().to_owned()
        }
    };
    // A provisioned, configured dataset with data in its lake.
    let job = make_dataset("contacts").await;
    settle(&mut harness, &client, &org.id, &job).await;
    let contacts = "/v1/orgs/acme/datasets/contacts";
    let (status, draft) = json_call(
        &router,
        "POST",
        &format!("{contacts}/config/versions"),
        &key,
        Some(json!({"yaml": STARTER_YAML})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{draft}");
    let (status, published) = json_call(
        &router,
        "POST",
        &format!("{contacts}/config/versions/{}/publish", draft["version"]),
        &key,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    for id in published["jobs_enqueued"].as_array().unwrap() {
        settle(&mut harness, &client, &org.id, id.as_str().unwrap()).await;
    }
    let (status, pushed) = json_call(
        &router,
        "POST",
        &format!("{contacts}/records/ingest"),
        &key,
        Some(json!({"source": "crm", "records": records("crm")})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{pushed}");
    settle(
        &mut harness,
        &client,
        &org.id,
        pushed["job"]["id"].as_str().unwrap(),
    )
    .await;

    let dataset = pg::get_dataset(&client, &org.id, "contacts")
        .await
        .unwrap()
        .unwrap();
    let data = PathBuf::from(dataset.env["ER_LAKE_DATA_PATH"].as_str().unwrap());
    let own_dir = PathBuf::from(&dataset.config_path)
        .parent()
        .unwrap()
        .to_path_buf();
    assert!(
        std::fs::read_dir(&data).map_or(0, Iterator::count) > 0,
        "the dataset has data before the purge: {}",
        data.display()
    );

    // --- the dataset DELETE -------------------------------------------------
    let (status, refused) = json_call(
        &router,
        "DELETE",
        "/v1/orgs/acme/datasets/default",
        &key,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "the default dataset goes with its org: {refused}"
    );
    let (status, queued) = json_call(&router, "DELETE", contacts, &key, None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
    assert_eq!(queued["state"], "purging", "{queued}");
    let (status, _) = json_call(&router, "GET", contacts, &key, None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a deleted dataset 404s at once"
    );
    let (status, listed) = json_call(&router, "GET", "/v1/orgs/acme/datasets", &key, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !listed.to_string().contains("\"contacts\""),
        "and leaves the listing: {listed}"
    );
    let (status, _) = json_call(&router, "DELETE", contacts, &key, None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a second delete finds nothing"
    );
    settle(
        &mut harness,
        &client,
        &org.id,
        queued["job_id"].as_str().unwrap(),
    )
    .await;
    assert!(!data.exists(), "the lake data is gone: {}", data.display());
    assert!(
        !own_dir.exists(),
        "and the dataset's directory: {}",
        own_dir.display()
    );
    let audited: i64 = client
        .query_one(
            "SELECT count(*) FROM audit_log \
             WHERE action = 'dataset.delete' AND org = 'acme' AND dataset = 'contacts'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(audited, 1, "the delete is audited");

    // --- the grace period ---------------------------------------------------
    let job = make_dataset("later").await;
    settle(&mut harness, &client, &org.id, &job).await;
    let (status, waiting) = json_call(
        &patient,
        "DELETE",
        "/v1/orgs/acme/datasets/later",
        &key,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{waiting}");
    let held: bool = client
        .query_one(
            "SELECT not_before > now() + interval '6 days' FROM jobs WHERE id = $1",
            &[&waiting["job_id"].as_str().unwrap()],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        held,
        "under the default grace the purge may not run for a week: {waiting}"
    );

    // --- the org purge ------------------------------------------------------
    let (status, _) = json_call(&router, "DELETE", "/v1/orgs/acme", &key, None).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a tenant admin cannot purge its org"
    );
    let (status, purge) = json_call(&router, "DELETE", "/v1/orgs/acme", "op-secret", None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{purge}");
    let (status, _) = json_call(&router, "GET", "/v1/orgs/acme/datasets", &key, None).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "every key is revoked at once"
    );
    // The operator still sees the org, in state `purging`, through the grace
    // period; the tenant's own routes are closed by the revoked keys.
    let (status, seen) = json_call(&router, "GET", "/v1/orgs/acme", "op-secret", None).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    assert_eq!(seen["state"], "purging", "{seen}");
    let org_dir = root.join("acme");
    assert!(org_dir.exists());
    settle(
        &mut harness,
        &client,
        &org.id,
        purge["job_id"].as_str().unwrap(),
    )
    .await;
    assert!(
        !org_dir.exists(),
        "the org's workspace is gone: {}",
        org_dir.display()
    );
    let audited: i64 = client
        .query_one(
            "SELECT count(*) FROM audit_log WHERE action = 'org.purge' AND org = 'acme'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(audited, 1, "the purge is audited");

    let _ = std::fs::remove_dir_all(&root);
}
