//! The HTTP surface over the real Postgres queue (behind `ER_TEST_PG_DSN`):
//! drives the axum app built with `AppState::with_pg`, so every request connects
//! to Postgres per-request exactly as production does. This is the queue of
//! `pg_e2e.rs` seen through `/v1/orgs/{org}/datasets/default/jobs`. Run with e.g.
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=er password=er dbname=er' \
//!     cargo test -p er-server --test pg_http

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;

fn op_request(method: &str, uri: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap()
}

async fn json_body(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn job_lifecycle_over_postgres_http() {
    let Some(db) = common::fresh_db("http").await else {
        return;
    };
    let dsn = db.dsn().to_string();

    // Clean slate + schema + the org the FK requires.
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/configs/acme.yaml")
        .await
        .unwrap();
    pg::ensure_org(&client, "other", "/configs/other.yaml")
        .await
        .unwrap();

    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    // Missing bearer is still 401 on the Postgres backend (auth precedes the DB).
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/orgs/acme/datasets/default/jobs")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"kind":"run"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // enqueue
    let resp = app
        .clone()
        .oneshot(op_request(
            "POST",
            "/v1/orgs/acme/datasets/default/jobs",
            Body::from(r#"{"kind":"run","priority":5}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let job = json_body(resp).await;
    let job_id = job["id"].as_str().unwrap().to_string();
    assert_eq!(job["state"], "queued");
    assert_eq!(job["kind"], "run");
    // The wire carries the org's id (a UUID), not its name.
    assert!(job["org_id"].as_str().is_some_and(|v| !v.is_empty()));
    assert_eq!(job["priority"], 5);

    // A job records WHO asked for it. `pg::enqueue` never set `created_by` —
    // only `enqueue_scheduled` did, hardcoding `'scheduler'` — so every job
    // submitted through the API had it NULL, and `job-detail.tsx`'s
    // `job-attribution` span (which renders exactly this field, stripping
    // `user:` and ` via key:…` off it) could never show anything. The column
    // existed the whole time.
    assert_eq!(
        job["created_by"], "operator",
        "a job must record its creator, got {job}"
    );

    // list sees exactly the one job
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            "/v1/orgs/acme/datasets/default/jobs",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let jobs = json_body(resp).await;
    assert_eq!(jobs["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(jobs["jobs"][0]["id"], job_id);

    // an existing org with no jobs lists empty (an unknown org is now a 404 —
    // the listing resolves the org first, like every org-scoped read)
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            "/v1/orgs/other/datasets/default/jobs",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(json_body(resp).await["jobs"].as_array().unwrap().len(), 0);

    // `limit` and `state` are HONOURED, not merely accepted. They used to be
    // neither: this handler had no `Query` extractor and `pg::list_jobs` passed
    // `i64::MAX`, while the BFF forwarded both, `useJobs` asked for `?limit=20`
    // and `grow-your-data.spec.ts` asked for `?limit=3` and then asserted
    // exactly three kinds — an assertion that cannot hold against an unbounded
    // list.
    for kind in ["second", "third"] {
        let resp = app
            .clone()
            .oneshot(op_request(
                "POST",
                "/v1/orgs/acme/datasets/default/jobs",
                Body::from(format!(r#"{{"kind":"{kind}"}}"#)),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
    }
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            "/v1/orgs/acme/datasets/default/jobs",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(
        json_body(resp).await["jobs"].as_array().unwrap().len(),
        3,
        "all three jobs exist, so a limited list below is a real restriction"
    );

    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            "/v1/orgs/acme/datasets/default/jobs?limit=2",
            Body::empty(),
        ))
        .await
        .unwrap();
    let limited = json_body(resp).await;
    assert_eq!(
        limited["jobs"].as_array().unwrap().len(),
        2,
        "?limit=2 must return two jobs, got {limited}"
    );

    // `state` likewise: everything is queued, so a filter on a state nothing is
    // in must return nothing rather than the whole list.
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            "/v1/orgs/acme/datasets/default/jobs?state=succeeded",
            Body::empty(),
        ))
        .await
        .unwrap();
    let filtered = json_body(resp).await;
    assert_eq!(
        filtered["jobs"].as_array().unwrap().len(),
        0,
        "?state=succeeded must filter, got {filtered}"
    );

    // ...and an unknown state is refused rather than silently ignored, matching
    // `GET /v1/jobs`.
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            "/v1/orgs/acme/datasets/default/jobs?state=nonsense",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // get the job by id
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            &format!("/v1/orgs/acme/datasets/default/jobs/{job_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["id"], job_id);

    // a job id scoped to the wrong org is a 404
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            &format!("/v1/orgs/other/datasets/default/jobs/{job_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // cancel
    let resp = app
        .clone()
        .oneshot(op_request(
            "POST",
            &format!("/v1/orgs/acme/datasets/default/jobs/{job_id}/cancel"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["state"], "canceled");

    // the cancel persisted
    let resp = app
        .clone()
        .oneshot(op_request(
            "GET",
            &format!("/v1/orgs/acme/datasets/default/jobs/{job_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(json_body(resp).await["state"], "canceled");

    // Resume enqueues a fresh planning job and leaves the canceled graph intact.
    let resp = app
        .clone()
        .oneshot(op_request(
            "POST",
            &format!("/v1/orgs/acme/datasets/default/jobs/{job_id}/resume"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resumed = json_body(resp).await;
    assert_eq!(resumed["state"], "queued");
    let resumed_id = resumed["job_id"].as_str().unwrap();
    assert_ne!(resumed_id, job_id);
    for (id, state) in [(job_id.as_str(), "canceled"), (resumed_id, "queued")] {
        let resp = app
            .clone()
            .oneshot(op_request(
                "GET",
                &format!("/v1/orgs/acme/datasets/default/jobs/{id}"),
                Body::empty(),
            ))
            .await
            .unwrap();
        assert_eq!(json_body(resp).await["state"], state);
    }

    // resuming a queued (non-failed/canceled) job is a 409
    let resp = app
        .clone()
        .oneshot(op_request(
            "POST",
            &format!("/v1/orgs/acme/datasets/default/jobs/{resumed_id}/resume"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // a genuinely absent job is a 404
    let resp = app
        .oneshot(op_request(
            "GET",
            "/v1/orgs/acme/datasets/default/jobs/01BOGUSULIDDOESNOTEXIST00",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}
