//! #1445: an org with two datasets, each at config v1, still boots.
//!
//! `ensure_default_dataset_for` runs on every boot and read the org's active
//! config version with `query_opt`. Config versions are numbered per dataset,
//! so a second dataset's own v1 made that read match two rows. RowCount then
//! failed `ensure_schema`, and every er-dev deploy with it.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_boot_multi_dataset

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");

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

#[tokio::test]
async fn an_org_whose_datasets_share_a_config_version_still_boots() {
    let Some(db) = common::fresh_db("boot_multi_dataset").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let root = std::env::temp_dir().join(format!("er_boot_multi_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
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
    for base in [
        "/v1/orgs/acme/datasets/default",
        "/v1/orgs/acme/datasets/crm2",
    ] {
        let (version, _) = draft_and_publish(&router, "op-secret", base, YAML).await;
        assert_eq!(version, 1, "each dataset numbers its own configs");
    }

    // The boot that every er-dev deploy failed at.
    pg::ensure_schema(&mut client)
        .await
        .expect("an org with two datasets at config v1 must still boot");
    let datasets: i64 = client
        .query_one(
            "SELECT count(*) FROM public.datasets d JOIN public.orgs o ON o.id = d.org_id \
             WHERE o.name = 'acme'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(datasets, 2, "the sweep created nothing extra");

    let _ = std::fs::remove_dir_all(&root);
}
