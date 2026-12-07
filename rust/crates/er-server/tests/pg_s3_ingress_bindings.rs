//! S3 ingress through bindings (#1606), behind `ER_TEST_PG_DSN`.
//!
//! What needs Postgres is pinned here: an operator's org-level S3 columns
//! converge onto a generated connection and one `continuous` binding per
//! mapped source, idempotently, carrying the existing cursor across; the
//! generated connection follows the columns and cannot be claimed or edited by
//! a tenant; a tenant's own S3 connection and cron binding reach the poller's
//! sweep read with their settings; and a poll stamps the binding.
//!
//! What does not: listing and downloading need a bucket and a role. The
//! choices that decide them — which prefix a key pattern lists, whether a
//! cadence is due — are pure functions with unit tests in `bindings.rs`, and
//! `pg_s3_ingest.rs` already says why the `Watcher` half is not here.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, dispatcher, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const DEFAULT_YAML: &str = include_str!("../../er-config/tests/fixtures/default.yaml");

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

async fn publish(app: &axum::Router, ds: &str) {
    let (status, body) = call(
        app,
        "POST",
        &format!("/v1/orgs/acme/datasets/{ds}/config/versions"),
        Some(json!({ "yaml": DEFAULT_YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let version = body["version"].as_i64().unwrap();
    let (status, body) = call(
        app,
        "POST",
        &format!("/v1/orgs/acme/datasets/{ds}/config/versions/{version}/publish"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn s3_ingress_rides_bindings_and_operator_columns_converge_onto_them() {
    let Some(db) = common::fresh_db("s3ingressbindings").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let tmp = std::env::temp_dir().join(format!("er_s3_bindings_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("drop")).unwrap();
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    // An org configured the operator way: the two S3 columns.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs",
        Some(json!({
            "name": "acme",
            "config_path": tmp.join("config.yaml").to_string_lossy(),
            "drop_root": tmp.join("drop").to_string_lossy(),
            "s3_ingest_bucket": "acme-drops",
            "s3_ingest_prefix": "inbound",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    publish(&app, "default").await;
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let ds = pg::get_dataset(&client, &org_id, "default")
        .await
        .unwrap()
        .unwrap()
        .id;

    // The cursor the operator-driven poller left: crm's last object.
    er_entities::s3_ingest_cursor::create::advance(
        &client,
        &er_ids::new_v7(),
        &org_id,
        Some(ds.as_str()),
        "crm",
        "inbound/crm/2026-12-01.csv",
        Some("\"etag-1\""),
        42,
        "delivery-0",
        None,
    )
    .await
    .unwrap();

    // ---- converge: a generated connection, one binding per mapped source ----
    let created = dispatcher::converge_operator_s3(&client).await.unwrap();
    assert_eq!(created, 3, "crm, billing and webforms each get a binding");
    assert_eq!(
        dispatcher::converge_operator_s3(&client).await.unwrap(),
        0,
        "and a second converge changes nothing"
    );
    let (_, connections) = call(&app, "GET", "/v1/orgs/acme/connections", None).await;
    let connections = connections.as_array().unwrap().clone();
    assert_eq!(connections.len(), 1, "{connections:?}");
    let generated = &connections[0];
    assert_eq!(generated["provider"], "s3");
    assert_eq!(generated["settings"]["identity"], "host");
    assert_eq!(generated["settings"]["bucket"], "acme-drops");
    assert_eq!(generated["settings"]["prefix"], "inbound");
    assert_eq!(generated["directions"], json!(["ingress"]));
    let generated_id = generated["id"].as_str().unwrap().to_string();
    let (_, bindings) = call(&app, "GET", "/v1/orgs/acme/datasets/default/bindings", None).await;
    let bindings = bindings.as_array().unwrap().clone();
    assert_eq!(bindings.len(), 3);
    assert!(
        bindings
            .iter()
            .all(|b| b["connection_id"] == generated_id.as_str()
                && b["cadence"] == "continuous"
                && b["read"]["key_pattern"] == "{source}/*.csv")
    );

    // The cursor carried over untouched: the binding feeds the same
    // (dataset, source) the cursor is keyed by, so the next poll compares the
    // bucket's newest object against the one already ingested.
    let (_, state) = call(
        &app,
        "GET",
        "/v1/orgs/acme/datasets/default/s3-ingest",
        None,
    )
    .await;
    let crm = state["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == "crm")
        .cloned()
        .expect("the seeded cursor is still there");
    assert_eq!(crm["object_key"], "inbound/crm/2026-12-01.csv");

    // ---- the generated connection is the operator's, not the tenant's ----
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/orgs/acme/connections/{generated_id}"),
        Some(json!({ "settings": { "bucket": "elsewhere", "region": "us-east-1", "role_arn": "arn:aws:iam::123456789012:role/x" } })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        Some(json!({
            "name": "mine", "provider": "s3",
            "settings": { "bucket": "someone-elses", "region": "us-east-1", "identity": "host" },
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a tenant can never claim this system's own identity: {body}"
    );

    // The operator edits the columns: the generated connection follows them.
    pg::upsert_org_byo(
        &client,
        "acme",
        &tmp.join("config.yaml").to_string_lossy(),
        &json!({}),
        Some(&tmp.join("drop").to_string_lossy()),
        Some("acme-drops"),
        Some("inbound/v2"),
    )
    .await
    .unwrap();
    assert_eq!(dispatcher::converge_operator_s3(&client).await.unwrap(), 0);
    let (_, read) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/connections/{generated_id}"),
        None,
    )
    .await;
    assert_eq!(read["settings"]["prefix"], "inbound/v2", "{read}");

    // ---- a tenant configures S3 ingress end to end, no operator involved ----
    assert!(
        pg::create_dataset_byo(
            &client,
            &org_id,
            "accounts",
            None,
            "person",
            &tmp.join("accounts.yaml").to_string_lossy(),
            &json!({}),
            Some(&tmp.join("drop").to_string_lossy()),
            None,
            None,
        )
        .await
        .unwrap()
    );
    publish(&app, "accounts").await;
    let (status, tenant) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        Some(json!({
            "name": "crm-exports", "provider": "s3", "directions": ["ingress"],
            "settings": {
                "bucket": "acme-crm-exports",
                "prefix": "nightly",
                "region": "us-east-1",
                "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{tenant}");
    let tenant_id = tenant["id"].as_str().unwrap().to_string();
    let (status, binding) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/accounts/bindings",
        Some(json!({
            "connection_id": tenant_id, "direction": "ingress", "source": "crm",
            "read": { "key_pattern": "exports/{source}/*.csv" }, "cadence": "*/10 * * * *",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{binding}");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/accounts/bindings",
        Some(json!({
            "connection_id": tenant_id, "direction": "ingress", "source": "billing",
            "read": { "key_pattern": "{source}/*.json" }, "cadence": "continuous",
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a key pattern the poller cannot read is refused when it is saved: {body}"
    );

    // ---- the sweep read sees both, with what the poller needs ----
    let swept = er_entities::dataset_binding::read::s3_sources(&client)
        .await
        .unwrap();
    assert_eq!(
        swept.len(),
        4,
        "three operator sources and the tenant's one"
    );
    let mine = swept
        .iter()
        .find(|r| r.binding_id == binding["id"].as_str().unwrap())
        .expect("the tenant's binding is swept");
    let settings = er_server::connections::s3_settings_stored(&mine.settings).unwrap();
    assert!(
        !settings.host_identity,
        "a tenant connection assumes its own role"
    );
    assert!(settings.external_id.starts_with("er-"));
    assert_eq!(
        er_server::bindings::s3_listing_prefix(&settings.prefix, mine.read_spec.as_ref()),
        "nightly/exports"
    );
    assert!(mine.last_polled_at.is_none());
    er_entities::dataset_binding::update::mark_polled(&client, &mine.binding_id)
        .await
        .unwrap();
    let after = er_entities::dataset_binding::read::s3_sources(&client)
        .await
        .unwrap();
    assert!(
        after
            .iter()
            .find(|r| r.binding_id == mine.binding_id)
            .and_then(|r| r.last_polled_at)
            .is_some(),
        "a poll stamps the binding, which is what keeps a cron to once a minute"
    );

    // A removed binding leaves the sweep.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!(
            "/v1/orgs/acme/datasets/accounts/bindings/{}",
            mine.binding_id
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        er_entities::dataset_binding::read::s3_sources(&client)
            .await
            .unwrap()
            .len(),
        3
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
