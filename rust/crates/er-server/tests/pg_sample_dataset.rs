//! The founder tour's sample dataset (#1787), behind `ER_TEST_PG_DSN`.
//!
//! A dataset flagged `sample` keeps up to `SAMPLE_RECORDS` of its records out
//! of the org's allowance. That makes the flag worth free records, so WHO may
//! set it is a security invariant: only the operator token, and only when the
//! dataset is created. Phase 1 is that invariant's regression test. A tenant
//! admin's key must not be able to create a sample dataset or flip an
//! existing one. Its findings are collected rather than asserted one by one,
//! so a run against code that lets the flag through names every path.
//!
//! Phase 2 is the exemption itself on a free workspace (200 records, no
//! buffer), measured the way #1687 measures it, from deliveries accepted and
//! not yet run. The sample's 198 records cost nothing, records past them
//! count, and a delivery into the real dataset is judged without the
//! sample's.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_sample_dataset

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::provision::{Mode, Profile};
use er_server::{AppState, SAMPLE_RECORDS, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const DEFAULT_YAML: &str = include_str!("../../er-config/tests/fixtures/default.yaml");

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    bearer: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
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

/// `n` crm records with ids `{prefix}0000…`, as a JSON push carries them.
fn records(prefix: &str, n: i64) -> Vec<Value> {
    (0..n)
        .map(|i| json!({ "crm_id": format!("{prefix}{i:04}"), "first_name": "Ada" }))
        .collect()
}

/// Whether the dataset exists and, if so, whether it is flagged a sample, as
/// the store holds it.
async fn flagged(client: &tokio_postgres::Client, org_id: &str, name: &str) -> Option<bool> {
    pg::get_dataset(client, org_id, name)
        .await
        .unwrap()
        .map(|d| d.sample)
}

/// Draft and publish `DEFAULT_YAML` on a dataset, so deliveries into it are
/// read against a real source spec.
async fn publish(app: &axum::Router, ds: &str) {
    let base = format!("/v1/orgs/acme/datasets/{ds}/config/versions");
    let (status, body) = call(
        app,
        "POST",
        &base,
        "op-secret",
        Some(json!({ "yaml": DEFAULT_YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let version = body["version"].as_i64().unwrap();
    let (status, body) = call(
        app,
        "POST",
        &format!("{base}/{version}/publish"),
        "op-secret",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn only_the_operator_makes_a_sample_and_a_sample_is_free_only_up_to_its_size() {
    let Some(db) = common::fresh_db("sample_dataset").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let root = std::env::temp_dir().join(format!("er_sample_dataset_{}", er_ids::new_v7()));
    std::fs::create_dir_all(root.join("drop")).unwrap();
    std::fs::create_dir_all(root.join("sample-drop")).unwrap();
    let template = root.join("starter.yaml");
    std::fs::write(&template, DEFAULT_YAML).unwrap();
    let config_path = root.join("config.yaml");
    std::fs::write(&config_path, DEFAULT_YAML).unwrap();
    let profile = Profile {
        mode: Mode::Local,
        root: root.join("tenants"),
        config_template: template,
        account_config_template: None,
        maint_dsn: None,
        data_template: None,
        env_extra: serde_json::Map::new(),
        account_env_extra: serde_json::Map::new(),
        engine_seed_dir: None,
    };
    let app =
        app(AppState::with_pg("op-secret".to_string(), dsn.clone())
            .with_provision(Ok(Some(profile))));

    // ---- setup: a BYO org, its admin key, a published config ---------------
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({
            "name": "acme",
            "config_path": config_path.to_string_lossy(),
            "drop_root": root.join("drop").to_string_lossy(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, issued) = call(
        &app,
        "POST",
        "/v1/orgs/acme/api-keys",
        "op-secret",
        Some(json!({ "role": "admin" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let admin = issued["key"].as_str().unwrap().to_owned();
    publish(&app, "default").await;
    let org = pg::get_org(&client, "acme").await.unwrap().unwrap();

    // ---- 1. only the operator makes a sample (the security invariant) ------
    let mut let_past: Vec<String> = Vec::new();

    // A tenant admin may create datasets, so this is not refused for lack of
    // the role: it is the flag alone that must be refused.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets",
        &admin,
        Some(json!({ "name": "meridian-sample", "entity_type": "person", "sample": true })),
    )
    .await;
    if status != StatusCode::FORBIDDEN {
        let_past.push(format!(
            "an admin key creating a sample dataset got {status}: {body}"
        ));
    }
    if flagged(&client, &org.id, "meridian-sample").await == Some(true) {
        let_past.push("an admin key's request left a dataset flagged as a sample".into());
    }

    // An ordinary dataset the admin creates is not a sample, and the admin
    // cannot make it one afterwards.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets",
        &admin,
        Some(json!({ "name": "web", "entity_type": "person" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let (status, body) = call(
        &app,
        "PATCH",
        "/v1/orgs/acme/datasets/web",
        &admin,
        Some(json!({ "sample": true })),
    )
    .await;
    if status.is_success() {
        let_past.push(format!(
            "an admin key's PATCH {{\"sample\": true}} was accepted with {status}: {body}"
        ));
    }
    if flagged(&client, &org.id, "web").await != Some(false) {
        let_past.push("an admin key's PATCH flagged an existing dataset as a sample".into());
    }
    // The display field the PATCH does own still changes.
    let (status, body) = call(
        &app,
        "PATCH",
        "/v1/orgs/acme/datasets/web",
        &admin,
        Some(json!({ "display_name": "Web leads" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sample"], false, "{body}");
    assert!(
        let_past.is_empty(),
        "a tenant key set the sample flag:\n  {}",
        let_past.join("\n  ")
    );

    // The operator token makes one, on the BYO path as well as the provisioned
    // one, and every reader sees the flag.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets",
        "op-secret",
        Some(json!({
            "name": "meridian-sample",
            "config_path": root.join("sample.yaml").to_string_lossy(),
            "drop_root": root.join("sample-drop").to_string_lossy(),
            "sample": true,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    std::fs::write(root.join("sample.yaml"), DEFAULT_YAML).unwrap();
    let (status, sample) = call(
        &app,
        "GET",
        "/v1/orgs/acme/datasets/meridian-sample",
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sample}");
    assert_eq!(sample["sample"], true, "{sample}");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets",
        "op-secret",
        Some(json!({ "name": "tour-auto", "entity_type": "person", "sample": true })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(flagged(&client, &org.id, "tour-auto").await, Some(true));
    // A second sample, active at once (BYO), for phase 2's shared exemption.
    std::fs::create_dir_all(root.join("two-drop")).unwrap();
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets",
        "op-secret",
        Some(json!({
            "name": "tour-two",
            "config_path": root.join("two.yaml").to_string_lossy(),
            "drop_root": root.join("two-drop").to_string_lossy(),
            "sample": true,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, listed) = call(&app, "GET", "/v1/orgs/acme/datasets", &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let samples: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["sample"] == true)
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        samples,
        ["meridian-sample", "tour-auto", "tour-two"],
        "{listed}"
    );

    // ---- 2. the exemption, on a free workspace ----------------------------
    publish(&app, "meridian-sample").await;
    publish(&app, "tour-two").await;
    let (status, body) = call(
        &app,
        "PATCH",
        "/v1/orgs/acme/allowance",
        "op-secret",
        Some(json!({ "plan": "free" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let push = |ds: &str| format!("/v1/orgs/acme/datasets/{ds}/records/ingest");
    let deliver = |ds: &'static str, prefix: &'static str, n: i64| {
        let app = app.clone();
        let uri = push(ds);
        async move {
            call(
                &app,
                "POST",
                &uri,
                "op-secret",
                Some(json!({ "source": "crm", "records": records(prefix, n) })),
            )
            .await
        }
    };

    // The tour's sample, whole: accepted, and it costs the plan nothing.
    let (status, body) = deliver("meridian-sample", "S", SAMPLE_RECORDS).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    // Five records past the bundle, into the sample: they count, and fit.
    let (status, body) = deliver("meridian-sample", "X", 5).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    // The real dataset is judged without the sample's 198, but with the five
    // past it: 196 would make 201.
    let (status, body) = deliver("default", "R", 196).await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    let detail = body["detail"].as_str().unwrap();
    assert!(detail.starts_with("Free plan — 200 records: "), "{body}");
    assert!(
        detail.contains("not yet run will add 5,"),
        "only the records past the sample count as in flight: {body}"
    );
    assert!(detail.contains("would add 196 more"), "{body}");
    // 195 lands exactly on 200.
    let (status, body) = deliver("default", "R", 195).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    // A second sample dataset shares the one exemption: its records count.
    let (status, body) = deliver("tour-two", "T", 1).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the exemption is the bundle's size org-wide, not per sample: {body}"
    );
    let (status, body) = deliver("default", "Z", 1).await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");

    // The usage report names the sample. Its lake holds nothing yet (no run
    // happened), so nothing is exempt yet.
    let (status, usage) = call(&app, "GET", "/v1/orgs/acme/usage", &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{usage}");
    assert_eq!(usage["exempt"], 0, "{usage}");
    let sample_row = usage["datasets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "meridian-sample")
        .cloned()
        .unwrap_or_else(|| panic!("the sample is reported: {usage}"));
    assert_eq!(sample_row["sample"], true, "{usage}");

    let _ = std::fs::remove_dir_all(&root);
}
