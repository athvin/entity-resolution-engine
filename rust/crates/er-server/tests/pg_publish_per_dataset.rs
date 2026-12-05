//! #1649: every dataset of an org gets its OWN publish jobs.
//!
//! `publish_config_version` keyed its train and rebuild jobs on the publish
//! event alone — `publish:1:from:none:train` for any dataset's first publish
//! of v1 — while `jobs_idempotency` is unique on `(org, key)` and the enqueue
//! returns the existing row on a conflict. So the second dataset of an org to
//! publish v1 was answered with the FIRST dataset's jobs: it never trained,
//! never rebuilt, and polling the job ids it was handed on its own dataset
//! answered 404. Seen live in dev while seeding the #1577 deploy canary.
//!
//! The phases, in order, on one org with two datasets:
//!   1. each dataset publishes v1 and is answered with two jobs of its own —
//!      disjoint ids, each row carrying that dataset, each readable on it;
//!   2. a retried publish (the same request again) enqueues nothing, so moving
//!      the dataset into the key did not buy a duplicate rebuild: the retry
//!      classifies against the version it already made active, a no-change
//!      publish, whatever the key;
//!   3. the next publish on one dataset (v2) is still its own event.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_publish_per_dataset

use std::collections::BTreeSet;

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

/// Publish `version` of `ds` and return the response body (asserting the 200).
async fn publish(router: &axum::Router, key: &str, ds: &str, version: i64) -> Value {
    let (status, body) = call(
        router,
        "POST",
        &format!("/v1/orgs/acme/datasets/{ds}/config/versions/{version}/publish"),
        key,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "publish {ds} v{version}: {body}");
    body
}

/// Draft `yaml` on `ds` and return its version number.
async fn draft(router: &axum::Router, key: &str, ds: &str, yaml: &str) -> i64 {
    let (status, body) = call(
        router,
        "POST",
        &format!("/v1/orgs/acme/datasets/{ds}/config/versions"),
        key,
        Some(json!({ "yaml": yaml })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "draft on {ds}: {body}");
    body["version"].as_i64().unwrap()
}

fn job_ids(published: &Value) -> Vec<String> {
    published["jobs_enqueued"]
        .as_array()
        .unwrap_or_else(|| panic!("jobs_enqueued is an array: {published}"))
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect()
}

/// `(dataset name, kind)` of a job row, read from the table rather than the
/// API so the assertion does not depend on the route's own scoping.
async fn job_row(client: &tokio_postgres::Client, job_id: &str) -> (String, String) {
    let row = client
        .query_one(
            "SELECT d.name, j.kind FROM public.jobs j \
             JOIN public.datasets d ON d.id = j.dataset_id WHERE j.id = $1",
            &[&job_id],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}

/// How many `kind` jobs `ds` has, however they were keyed.
async fn count_kind(client: &tokio_postgres::Client, ds: &str, kind: &str) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM public.jobs j \
             JOIN public.datasets d ON d.id = j.dataset_id \
             WHERE d.name = $1 AND j.kind = $2",
            &[&ds, &kind],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn each_dataset_of_an_org_gets_its_own_publish_jobs() {
    let Some(db) = common::fresh_db("publish_per_dataset").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    let root = std::env::temp_dir().join(format!("er_publish_per_ds_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    // --- Setup: one BYO org and a second BYO dataset, both active at once
    // and neither with a published config yet. -------------------------------
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({
            "name": "acme",
            "config_path": root.join("default.yaml").to_string_lossy(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets",
        "op-secret",
        Some(json!({
            "name": "bulk",
            "config_path": root.join("bulk.yaml").to_string_lossy(),
        })),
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

    // --- 1. Both datasets publish v1, and each gets its own jobs ------------
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for ds in ["default", "bulk"] {
        let v1 = draft(&router, &admin, ds, YAML).await;
        assert_eq!(v1, 1, "{ds}'s first draft is v1 — the colliding event");
        let published = publish(&router, &admin, ds, v1).await;
        assert_eq!(published["tier"], "C", "first publish of {ds}: {published}");
        let ids = job_ids(&published);
        assert_eq!(ids.len(), 2, "train + rebuild for {ds}: {published}");
        for id in &ids {
            assert!(
                seen.insert(id.clone()),
                "{ds} was answered with job {id}, which another dataset's \
                 publish already owns — the publish key is not dataset-scoped"
            );
            let (owner, _) = job_row(&client, id).await;
            assert_eq!(owner, ds, "job {id} runs against {owner}, not {ds}");
            let (status, job) = call(
                &router,
                "GET",
                &format!("/v1/orgs/acme/datasets/{ds}/jobs/{id}"),
                &admin,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{ds} can poll its own job: {job}");
        }
        let mut kinds: Vec<String> = Vec::new();
        for id in &ids {
            kinds.push(job_row(&client, id).await.1);
        }
        kinds.sort();
        assert_eq!(kinds, ["run_all_full", "train"], "{ds}: {published}");
    }
    for ds in ["default", "bulk"] {
        assert_eq!(
            count_kind(&client, ds, "train").await,
            1,
            "{ds} trains once"
        );
    }

    // --- 2. A retried publish enqueues nothing new --------------------------
    // The same request again. The dataset already points at v1, so this is a
    // no-change publish and queues no rebuild — which is what makes the key
    // format change safe for datasets published before it: a retry never
    // reaches the key at all.
    let again = publish(&router, &admin, "bulk", 1).await;
    assert!(
        again["tier"].is_null(),
        "a republish of the active v1: {again}"
    );
    assert!(job_ids(&again).is_empty(), "{again}");
    for ds in ["default", "bulk"] {
        assert_eq!(
            count_kind(&client, ds, "train").await,
            1,
            "{ds}: a retry must not train again"
        );
        assert_eq!(
            count_kind(&client, ds, "run_all_full").await,
            1,
            "{ds}: a retry must not rebuild again"
        );
    }

    // --- 3. The next publish is still the dataset's own event ---------------
    // Same v2 on both: `2:from:1@<stamp>` differs per dataset by the stamp
    // already, so this pins that the dataset key composes with the #530 event
    // rather than replacing it.
    let edited = YAML.replace("auto_merge: 0.95", "auto_merge: 0.97");
    assert_ne!(edited, YAML, "the threshold edit must apply");
    for ds in ["default", "bulk"] {
        let v2 = draft(&router, &admin, ds, &edited).await;
        let published = publish(&router, &admin, ds, v2).await;
        assert_eq!(published["tier"], "A", "{ds}: {published}");
        let ids = job_ids(&published);
        assert_eq!(ids.len(), 1, "{ds}: one rebuild: {published}");
        assert!(seen.insert(ids[0].clone()), "{ds}'s v2 rebuild is new");
        assert_eq!(job_row(&client, &ids[0]).await.0, ds);
    }

    let _ = std::fs::remove_dir_all(&root);
}
