//! The connector (#1848) on a real control plane, gated on `ER_TEST_PG_DSN`.
//!
//! Only the connector — the dispatcher, whose identity is the one role that
//! may assume a customer's — reaches into a customer's account. What this
//! pins:
//!
//!   * **the API never runs an S3 test itself**: with no connector answering,
//!     `POST …/test` waits and says so with a 503 naming the connector, and the
//!     connection's health is untouched;
//!   * **a test nobody answered in time is never run late**: the connector
//!     skips a request older than its freshness window;
//!   * **the round trip**: with the connector's checks lane running, the same
//!     call answers 200 with the connector's own outcome, which is also the
//!     connection's recorded health and the request row's;
//!   * **the delivery push is the connector's alone**: the job loop's control
//!     claim never takes `push_delivery`, and the connector's claim takes
//!     nothing else.
//!
//! The role here can never be assumed (its region does not resolve), so every
//! outcome is a deterministic refusal; the real assumption is proven against a
//! second account on dev.
//!
//! Its own file because it owns its database.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::dags::{self, JobKind};
use er_server::{AppState, app, pg, result_delivery, taskpg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const EPOCH: &str = "epoch-connector-test";

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    bearer: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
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

async fn connection_health(
    client: &tokio_postgres::Client,
    connection_id: &str,
) -> (Option<bool>, Option<String>) {
    client
        .query_one(
            "SELECT last_check_ok, last_check_detail FROM public.connections WHERE id = $1",
            &[&connection_id],
        )
        .await
        .map(|r| (r.get::<_, Option<bool>>(0), r.get::<_, Option<String>>(1)))
        .unwrap()
}

#[tokio::test]
async fn only_the_connector_reaches_a_customers_account() {
    let Some(db) = common::fresh_db("connector").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let tmp = std::env::temp_dir().join(format!("er_connector_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("drop")).unwrap();
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({
            "name": "acme",
            "config_path": tmp.join("config.yaml").to_string_lossy(),
            "drop_root": tmp.join("drop").to_string_lossy(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/api-keys",
        "op-secret",
        Some(json!({ "role": "admin" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let admin = body["key"].as_str().unwrap().to_string();
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(json!({
            "name": "drops",
            "provider": "s3",
            "settings": {
                "bucket": "acme-drops",
                "prefix": "crm/",
                "region": "us-nowhere-9",
                "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let connection_id = body["id"].as_str().unwrap().to_string();
    let org_id = pg::get_org(&client, "acme").await.unwrap().unwrap().id;
    let test_uri = format!("/v1/orgs/acme/connections/{connection_id}/test");
    // ---- no connector: the API waits, then says so; nothing was tested ----
    let started = std::time::Instant::now();
    let (status, body) = call(&app, "POST", &test_uri, &admin, None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(
        body["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("connector"),
        "{body}"
    );
    assert!(started.elapsed() >= er_server::connector::CHECK_WAIT);
    assert_eq!(
        connection_health(&client, &connection_id).await,
        (None, None),
        "the API never tests an S3 connection itself"
    );

    // ---- a request its caller gave up on is never run late ----
    client
        .execute(
            "UPDATE public.connection_checks SET created_at = now() - interval '5 minutes'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(er_server::connector::check_pass(&client).await.unwrap(), 0);
    assert_eq!(
        connection_health(&client, &connection_id).await,
        (None, None)
    );

    // ---- with the connector's checks lane running: the round trip ----
    let lane_dsn = dsn.clone();
    let lane = tokio::spawn(async move {
        let lane_client = pg::connect(&lane_dsn).await.unwrap();
        loop {
            er_server::connector::check_pass(&lane_client)
                .await
                .unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
    let (status, body) = call(&app, "POST", &test_uri, &admin, None).await;
    lane.abort();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], false, "{body}");
    let detail = body["detail"].as_str().unwrap_or_default().to_string();
    assert!(
        detail.contains("s3.us-nowhere-9.amazonaws.com"),
        "the connector's own outcome, from the endpoint it checked: {detail}"
    );
    assert_eq!(
        connection_health(&client, &connection_id).await,
        (Some(false), Some(detail.clone())),
        "the connector recorded the outcome as the connection's health"
    );
    let answered: Vec<(Option<bool>, Option<String>)> = client
        .query(
            "SELECT ok, detail FROM public.connection_checks \
             WHERE finished_at IS NOT NULL AND claimed_at IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(answered, vec![(Some(false), Some(detail))]);

    // ---- the push is the connector's claim, and only the push ----
    let dataset_id = pg::default_dataset_id(&client, &org_id)
        .await
        .unwrap()
        .expect("the org's default dataset");
    pg::enqueue(
        &client,
        &org_id,
        Some(&dataset_id),
        result_delivery::KIND,
        0,
        None,
        Some(&json!({ "binding_id": "b-unused", "trigger": "manual" })),
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let job = pg::claim(&client, 1)
        .await
        .unwrap()
        .expect("the deliver job");
    taskpg::plan(
        &mut client,
        &job,
        &dags::dag_for(JobKind::Deliver),
        EPOCH,
        None,
    )
    .await
    .unwrap();
    let push = taskpg::attempt_id(&job.id, result_delivery::PUSH_TASK, 1);
    let prepare = taskpg::attempt_id(&job.id, "prepare_delivery", 1);
    for id in [&push, &prepare] {
        er_entities::task_instance::update::mark_scheduled(&client, &json!({}), id, 0)
            .await
            .unwrap();
    }
    let control = er_entities::task_instance::update::claim_control(
        &client,
        EPOCH,
        result_delivery::PUSH_TASK,
    )
    .await
    .unwrap();
    assert_eq!(
        control.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        [prepare.as_str()],
        "the job loop's control claim takes prepare, never the push"
    );
    assert!(
        er_entities::task_instance::update::claim_control(
            &client,
            EPOCH,
            result_delivery::PUSH_TASK
        )
        .await
        .unwrap()
        .is_empty(),
        "and nothing else is claimable by it"
    );
    let pushed = er_entities::task_instance::update::claim_connector(
        &client,
        EPOCH,
        result_delivery::PUSH_TASK,
    )
    .await
    .unwrap();
    assert_eq!(
        pushed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        [push.as_str()],
        "the connector's claim takes the push"
    );
    assert_eq!(pushed[0].owner_epoch.as_deref(), Some(EPOCH));
    let _ = std::fs::remove_dir_all(&tmp);
}
