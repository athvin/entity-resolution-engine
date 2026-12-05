//! `GET /v1/orgs/{org}/ai-usage` (#1696): the model calls er-server made for
//! an org, summed per purpose over a window, for the usage panel to show
//! beside the web app's own meter. Every row is counted, an abstention
//! included; another org's rows and rows before the window are not.
//!
//! Its own file because it creates orgs and owns its database.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const DEFAULT_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");

fn req(method: &str, uri: &str, bearer: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn call(router: &axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let resp = router.clone().oneshot(request).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_ai_meter_sums_an_orgs_calls_per_purpose_in_the_window() {
    let Some(db) = common::fresh_db("ai_usage").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    let config_path = std::env::temp_dir().join(format!("er_ai_usage_{}.yaml", std::process::id()));
    std::fs::write(&config_path, DEFAULT_YAML).unwrap();
    for name in ["acme", "other"] {
        let (status, _) = call(
            &router,
            req(
                "POST",
                "/v1/orgs",
                "op-secret",
                &json!({ "name": name, "config_path": config_path.to_string_lossy() }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let acme = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let other = pg::org_id_by_name(&client, "other").await.unwrap().unwrap();
    let acme_ds = common::default_dataset(&client, "acme").await;
    let other_ds = common::default_dataset(&client, "other").await;

    // Two review jobs, one interactive call with an abstention, one row an
    // old window leaves out, and another org's row.
    let record =
        |org: &str, ds: &str, job: &str, purpose: &str, calls: i64, abst: i64, tin: i64| {
            let (org, ds, job, purpose) = (
                org.to_string(),
                ds.to_string(),
                job.to_string(),
                purpose.to_string(),
            );
            let client = &client;
            async move {
                er_entities::ai_usage_record::create::record(
                    client,
                    &er_ids::new_v7(),
                    &org,
                    &ds,
                    &job,
                    &purpose,
                    "claude-opus-5-5",
                    calls,
                    abst,
                    tin,
                    100,
                )
                .await
                .unwrap();
            }
        };
    record(&acme, &acme_ds, "job-1", "review_adjudicate", 3, 0, 900).await;
    record(&acme, &acme_ds, "job-2", "review_adjudicate", 2, 1, 600).await;
    record(&acme, &acme_ds, "request:1", "source_analysis", 1, 1, 400).await;
    record(&acme, &acme_ds, "job-old", "review_adjudicate", 9, 0, 9000).await;
    record(&other, &other_ds, "job-x", "review_adjudicate", 7, 0, 7000).await;
    client
        .execute(
            "UPDATE public.ai_usage_records SET created_at = now() - interval '40 days'
             WHERE job_id = 'job-old'",
            &[],
        )
        .await
        .unwrap();

    let viewer = call(
        &router,
        req(
            "POST",
            "/v1/orgs/acme/api-keys",
            "op-secret",
            &json!({ "role": "viewer" }),
        ),
    )
    .await
    .1["key"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, usage) = call(
        &router,
        req("GET", "/v1/orgs/acme/ai-usage", &viewer, &json!(null)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{usage}");
    assert_eq!(usage["days"], 30);
    assert_eq!(
        usage["rows"],
        json!([
            { "purpose": "review_adjudicate", "calls": 5, "abstentions": 1, "tokens": 1700 },
            { "purpose": "source_analysis", "calls": 1, "abstentions": 1, "tokens": 500 },
        ]),
        "summed per purpose, an abstention counted, the old row and the other org's left out"
    );
    let (status, wide) = call(
        &router,
        req(
            "GET",
            "/v1/orgs/acme/ai-usage?days=60",
            &viewer,
            &json!(null),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        wide["rows"][0]["calls"], 14,
        "a wider window takes the old row in"
    );
    let (status, _) = call(
        &router,
        req(
            "GET",
            "/v1/orgs/acme/ai-usage?days=0",
            &viewer,
            &json!(null),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &router,
        req("GET", "/v1/orgs/other/ai-usage", &viewer, &json!(null)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "another org's meter is not there to see"
    );
}
