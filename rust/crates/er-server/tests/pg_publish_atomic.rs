//! #1672: a publish and the rebuild jobs it owes commit together.
//!
//! `publish_config_version` marked the version published and repointed the
//! dataset first, committed, and only then enqueued the tier's jobs. When the
//! enqueue failed, the caller got a 5xx and retried. The retry classified the
//! version against the ACTIVE config, which by then was the same version, so
//! it saw no change, enqueued nothing and answered 200. The dataset was left
//! pointing at a config its lake was never rebuilt from, with nothing queued
//! to rebuild it.
//!
//! The phases, on one org:
//!   1. an enqueue that fails (a trigger refuses the `train` insert) fails the
//!      publish WHOLE: the dataset still has no active config, the version is
//!      still a draft, and no job was left behind;
//!   2. the retry, with the fault gone, is the first publish it always was:
//!      tier C, a train job and a rebuild;
//!   3. a further retry is a no-op, not a second rebuild.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_publish_atomic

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

/// The default dataset's active version and its v1 row's state.
async fn dataset_state(client: &tokio_postgres::Client) -> (Option<i64>, String) {
    let row = client
        .query_one(
            "SELECT d.active_config_version, cv.state \
             FROM public.datasets d JOIN public.orgs o ON o.id = d.org_id \
             JOIN public.config_versions cv ON cv.dataset_id = d.id AND cv.version = 1 \
             WHERE o.name = 'acme' AND d.name = 'default'",
            &[],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}

async fn jobs_of(client: &tokio_postgres::Client, kind: &str) -> i64 {
    client
        .query_one("SELECT count(*) FROM public.jobs WHERE kind = $1", &[&kind])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn a_publish_and_its_jobs_commit_together() {
    let Some(db) = common::fresh_db("publish_atomic").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    let root = std::env::temp_dir().join(format!("er_publish_atomic_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({ "name": "acme", "config_path": root.join("default.yaml").to_string_lossy() })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, issued) = call(
        &router,
        "POST",
        "/v1/orgs/acme/api-keys",
        "op-secret",
        Some(json!({ "role": "admin" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let admin = issued["key"].as_str().unwrap().to_owned();
    let (status, draft) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets/default/config/versions",
        &admin,
        Some(json!({ "yaml": YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{draft}");
    assert_eq!(draft["version"], 1);
    let publish = || {
        let router = router.clone();
        let admin = admin.clone();
        async move {
            call(
                &router,
                "POST",
                "/v1/orgs/acme/datasets/default/config/versions/1/publish",
                &admin,
                None,
            )
            .await
        }
    };

    // --- 1. The enqueue fails, so the publish fails whole -------------------
    // The `run_all_full` insert is the fault's target, so the train job is
    // already in when the publish fails: the test shows that one rolls back
    // too, rather than only showing a failure before any job was written.
    client
        .batch_execute(
            "CREATE FUNCTION refuse_rebuild() RETURNS trigger AS $$ \
             BEGIN IF NEW.kind = 'run_all_full' THEN \
               RAISE EXCEPTION 'injected: the rebuild enqueue fails'; \
             END IF; RETURN NEW; END $$ LANGUAGE plpgsql; \
             CREATE TRIGGER refuse_rebuild BEFORE INSERT ON public.jobs \
               FOR EACH ROW EXECUTE FUNCTION refuse_rebuild();",
        )
        .await
        .unwrap();
    let (status, body) = publish().await;
    assert!(
        status.is_server_error(),
        "the injected fault fails the publish: {status} {body}"
    );
    assert_eq!(
        dataset_state(&client).await,
        (None, "draft".to_owned()),
        "a publish whose jobs could not be queued must not be half-applied: \
         the dataset still points at no config, and v1 is still a draft"
    );
    assert_eq!(
        jobs_of(&client, "train").await,
        0,
        "the train job queued before the fault rolled back with it"
    );

    // --- 2. The retry is the first publish it always was ---------------------
    client
        .batch_execute(
            "DROP TRIGGER refuse_rebuild ON public.jobs; DROP FUNCTION refuse_rebuild();",
        )
        .await
        .unwrap();
    let (status, body) = publish().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["tier"], "C",
        "the retry is still a first publish: {body}"
    );
    assert_eq!(
        body["jobs_enqueued"].as_array().map(Vec::len),
        Some(2),
        "the retry queues the train and the rebuild the failed attempt owed: {body}"
    );
    assert_eq!(
        dataset_state(&client).await,
        (Some(1), "published".to_owned())
    );
    assert_eq!(jobs_of(&client, "train").await, 1);
    assert_eq!(jobs_of(&client, "run_all_full").await, 1);

    // --- 3. A further retry is a no-op --------------------------------------
    let (status, body) = publish().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["tier"].is_null(), "{body}");
    assert_eq!(jobs_of(&client, "train").await, 1);
    assert_eq!(jobs_of(&client, "run_all_full").await, 1);

    let _ = std::fs::remove_dir_all(&root);
}
