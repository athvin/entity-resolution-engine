//! #1444: model versions are keyed per dataset, not per org.
//!
//! Before it, `matching_models` carried two org-scoped uniques: `(org_id,
//! name, version)` and `(org_id, name) WHERE active`. The statements
//! allocate and activate per dataset, so a second dataset's first model
//! under the default name was a unique violation (a 500). Found live on
//! er-dev while setting up #558. Activating a second dataset's `default`
//! would have collided with the first dataset's active one in the same way.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_model_per_dataset

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const MODEL: &str = include_str!("../../../../fixtures/static/model_test_v1.json");

async fn call(
    router: &axum::Router,
    method: &str,
    uri: &str,
    key: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn draft_and_publish(
    router: &axum::Router,
    key: &str,
    base: &str,
    yaml: &str,
) -> (i64, Value) {
    let (status, created) = call(
        router,
        "POST",
        &format!("{base}/config/versions"),
        key,
        Some(json!({ "yaml": yaml })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let version = created["version"].as_i64().unwrap();
    let (status, published) = call(
        router,
        "POST",
        &format!("{base}/config/versions/{version}/publish"),
        key,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    (version, published)
}

async fn upload_and_activate(router: &axum::Router, base: &str, label: &str) -> i64 {
    let (status, created) = call(
        router,
        "POST",
        &format!("{base}/models/versions"),
        "op-secret",
        Some(json!({ "model_json": MODEL, "model_version_label": label })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{base}: {created}");
    assert_eq!(created["name"], "default", "{created}");
    let version = created["version"].as_i64().unwrap();
    let (status, activated) = call(
        router,
        "POST",
        &format!("{base}/models/default/versions/{version}/activate"),
        "op-secret",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{base}: {activated}");
    version
}

async fn active_version(router: &axum::Router, base: &str) -> Vec<(String, i64)> {
    let (status, listed) = call(router, "GET", &format!("{base}/models"), "op-secret", None).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    listed["active"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["name"].as_str().unwrap().to_owned(),
                a["version"].as_i64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn each_dataset_numbers_and_activates_its_own_models() {
    let Some(db) = common::fresh_db("model_per_dataset").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let root = std::env::temp_dir().join(format!("er_model_per_dataset_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    // Setup: a BYO org and a second BYO dataset, each with a published config
    // (a model upload reads the dataset's entity type from it).
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({ "name": "acme", "config_path": root.join("default.yaml").to_string_lossy() })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets",
        "op-secret",
        Some(json!({ "name": "crm2", "config_path": root.join("crm2.yaml").to_string_lossy() })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let first = "/v1/orgs/acme/datasets/default";
    let second = "/v1/orgs/acme/datasets/crm2";
    for base in [first, second] {
        draft_and_publish(&router, "op-secret", base, YAML).await;
    }

    // 1. The second dataset's first `default` model is its own version 1.
    // This was the 500.
    assert_eq!(upload_and_activate(&router, first, "a1").await, 1);
    assert_eq!(upload_and_activate(&router, second, "b1").await, 1);
    assert_eq!(
        active_version(&router, first).await,
        [("default".to_owned(), 1)]
    );
    assert_eq!(
        active_version(&router, second).await,
        [("default".to_owned(), 1)]
    );

    // 2. Activating in one dataset leaves the other's active model alone.
    assert_eq!(upload_and_activate(&router, second, "b2").await, 2);
    assert_eq!(
        active_version(&router, second).await,
        [("default".to_owned(), 2)]
    );
    assert_eq!(
        active_version(&router, first).await,
        [("default".to_owned(), 1)],
        "the first dataset's active model is untouched"
    );

    // 3. The store carries only the per-dataset keys. The baseline no longer
    // creates the org-scoped ones, and fixup 0007 drops them from a store
    // that has them (pg_schema_replay covers the aged-store replay).
    let names: Vec<String> = client
        .query(
            "SELECT indexname FROM pg_indexes WHERE schemaname = 'public' \
             AND tablename = 'matching_models' ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert!(
        names
            .iter()
            .any(|n| n == "matching_models_dataset_name_version"),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .any(|n| n == "matching_models_one_active_per_dataset_name"),
        "{names:?}"
    );
    assert!(
        !names
            .iter()
            .any(|n| n == "matching_models_org_name_version"),
        "{names:?}"
    );
    assert!(
        !names
            .iter()
            .any(|n| n == "matching_models_one_active_per_name"),
        "{names:?}"
    );

    let _ = std::fs::remove_dir_all(&root);
}
