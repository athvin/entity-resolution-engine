//! The record allowance on every path a delivery takes (#1687), behind
//! `ER_TEST_PG_DSN`. A free workspace (200 records, no buffer) is filled not by
//! what its lake holds — it holds nothing here; no run happens — but by
//! deliveries accepted and not yet run, and the three ways records arrive must
//! all count them:
//!
//! 1. the JSON push: a delivery still queued counts, so a second that would
//!    pass 200 is refused, while re-sending the queued records adds nothing;
//! 2. S3 ingress (the binding poller, #1606): a downloaded object that would
//!    pass the limit lands nothing and queues nothing;
//! 3. the Salesforce extract: its published delivery is refused before the
//!    ingest run is queued, and the job fails with the plan's reason.
//!
//! The refusals are collected rather than asserted one by one so the test, run
//! against code without the checks, names every path that let records past.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_dag::{ControlCtx, ControlTask, Outcome, Plan, WorkOrder};
use er_server::dags::control::AdvanceSfCursor;
use er_server::dags::plans::ExtractReport;
use er_server::{AppState, app, delivery, dispatcher, pg};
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

/// `n` crm records with ids `{prefix}0000…`, as a JSON push carries them.
fn records(prefix: &str, n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| json!({ "crm_id": format!("{prefix}{i:04}"), "first_name": "Ada" }))
        .collect()
}

/// The same records as the crm CSV a file, an S3 object or an extract carries.
fn crm_csv(prefix: &str, n: usize) -> String {
    use std::fmt::Write as _;
    let mut csv = String::from("crm_id,last_modified,first_name\n");
    for i in 0..n {
        let _ = writeln!(csv, "{prefix}{i:04},2026-12-01,Ada");
    }
    csv
}

async fn queued_ingest_runs(client: &tokio_postgres::Client, org_id: &str) -> usize {
    er_entities::job::read::list(client, Some(org_id), None, Some("queued"), 200)
        .await
        .unwrap()
        .into_iter()
        .filter(|j| j.kind == "run_all_incremental")
        .count()
}

#[tokio::test]
async fn every_delivery_path_counts_what_is_in_flight_against_the_allowance() {
    let Some(db) = common::fresh_db("allowance_ingress").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let tmp = std::env::temp_dir().join(format!("er_allowance_ingress_{}", er_ids::new_v7()));
    std::fs::create_dir_all(tmp.join("drop")).unwrap();
    let config_path = tmp.join("config.yaml");
    std::fs::write(&config_path, DEFAULT_YAML).unwrap();
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    // ---- a free workspace with a published config and nothing in its lake --
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs",
        Some(json!({
            "name": "acme",
            "config_path": config_path.to_string_lossy(),
            "drop_root": tmp.join("drop").to_string_lossy(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/default/config/versions",
        Some(json!({ "yaml": DEFAULT_YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let version = body["version"].as_i64().unwrap();
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/orgs/acme/datasets/default/config/versions/{version}/publish"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        &app,
        "PATCH",
        "/v1/orgs/acme/allowance",
        Some(json!({ "plan": "free" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let org = pg::get_org(&client, "acme").await.unwrap().unwrap();
    let dataset = pg::get_dataset(&client, &org.id, "default")
        .await
        .unwrap()
        .unwrap();
    let drop_root = dataset.drop_root.clone().unwrap();
    let config = er_config::load_config_str(DEFAULT_YAML).unwrap();
    let spec = &config.sources["crm"];
    let push = "/v1/orgs/acme/datasets/default/records/ingest";
    let mut let_past: Vec<String> = Vec::new();

    // ---- 1. the JSON push: a queued delivery counts ------------------------
    // 150 new records, accepted and queued; nothing runs, so the lake still
    // holds none of them.
    let (status, body) = call(
        &app,
        "POST",
        push,
        Some(json!({ "source": "crm", "records": records("A", 150) })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(queued_ingest_runs(&client, &org.id).await, 1);
    // 60 more would make 210 with the 150 still queued.
    let (status, body) = call(
        &app,
        "POST",
        push,
        Some(json!({ "source": "crm", "records": records("B", 60) })),
    )
    .await;
    if status == StatusCode::PAYMENT_REQUIRED {
        let detail = body["detail"].as_str().unwrap();
        assert!(detail.starts_with("Free plan — 200 records: "), "{body}");
        assert!(detail.contains("not yet run will add 150"), "{body}");
        assert!(detail.contains("would add 60 more"), "{body}");
        assert_eq!(
            queued_ingest_runs(&client, &org.id).await,
            1,
            "nothing queued"
        );
    } else {
        let_past.push(format!("push past 150 in flight: {status} {body}"));
    }
    // Re-sending the queued records adds none of them: 150, inside the plan.
    let (status, body) = call(
        &app,
        "POST",
        push,
        Some(json!({ "source": "crm", "records": records("A", 150) })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "records already in flight are not counted twice: {body}"
    );
    let queued = queued_ingest_runs(&client, &org.id).await;

    // ---- 2. S3 ingress: a downloaded object past the limit lands nothing ---
    let s3_delivery = er_ids::new_v7();
    let part = std::path::Path::new(&drop_root).join(format!(".crm.{s3_delivery}.csv.part"));
    let object = crm_csv("S", 60);
    std::fs::write(&part, &object).unwrap();
    let landing = dispatcher::land_s3_object(
        &client,
        &dispatcher::S3Object {
            org: &org,
            dataset: &dataset,
            spec,
            drop_root: &drop_root,
            source: "crm",
            delivery_id: &s3_delivery,
            part: &part,
            bytes: object.len() as u64,
        },
    )
    .await;
    match &landing {
        dispatcher::S3Landing::Refused(detail) => {
            assert!(detail.starts_with("Free plan — 200 records: "), "{detail}");
            assert!(detail.contains("would add 60 more"), "{detail}");
            assert!(
                !part.exists(),
                "the refused object's staged bytes are removed"
            );
            assert_eq!(queued_ingest_runs(&client, &org.id).await, queued);
        }
        other => let_past.push(format!("s3 object past the limit: {other:?}")),
    }

    // ---- 3. the Salesforce extract: refused before its run is queued -------
    let connection = pg::create_salesforce_connection(
        &client,
        &org.id,
        "prod",
        "https://example.my.salesforce.com",
        "client_credentials",
        "client-id",
        "client-secret",
        "v62.0",
    )
    .await
    .unwrap();
    let extract_delivery = er_ids::new_v7();
    let extracted = crm_csv("F", 60);
    std::fs::write(
        std::path::Path::new(&drop_root).join(format!(".crm.{extract_delivery}.csv.part")),
        &extracted,
    )
    .unwrap();
    let pin = delivery::publish(
        std::path::Path::new(&drop_root),
        &dataset.id,
        "crm",
        &extract_delivery,
        spec,
    )
    .unwrap();
    let order: WorkOrder = serde_json::from_value(json!({
        "org_id": org.id, "dataset_id": dataset.id, "job_id": er_ids::new_v7(),
        "run_id": "extract-run", "task_id": "advance_sf_cursor", "kind": "extract",
        "try_number": 1, "resource_class": null, "segment": null, "input": null,
        "params": {}, "lake_env": {"ER_CONFIG_PATH": config_path},
        "drop_root": drop_root,
    }))
    .unwrap();
    let report = ExtractReport {
        delivery: Some(pin),
        connection_id: connection,
        source: "crm".into(),
        object: "Contact".into(),
        delivery_id: extract_delivery,
        mode: "incremental".into(),
        rows: 60,
        bytes: i64::try_from(extracted.len()).unwrap(),
        watermark: Some("2026-12-01T00:00:00Z".into()),
    };
    let advanced = AdvanceSfCursor
        .run(
            &mut ControlCtx {
                order: &order,
                client: &client,
            },
            (Plan(report),),
        )
        .await;
    match advanced {
        Err(er_dag::TaskError::Failed(error)) => {
            let reason = error.to_string();
            assert!(reason.contains("Free plan — 200 records: "), "{reason}");
            assert!(reason.contains("would add 60 more"), "{reason}");
            assert_eq!(queued_ingest_runs(&client, &org.id).await, queued);
            assert!(
                er_entities::sf_extract_cursor::read::get(&client, &dataset.id, "crm")
                    .await
                    .unwrap()
                    .is_empty(),
                "the watermark does not move past refused rows"
            );
        }
        Err(er_dag::TaskError::Skip) => panic!("the extract's control task skipped"),
        Ok(Outcome::Done(..) | Outcome::NoOp(..)) => {
            let_past.push("salesforce extract past the limit: its run was queued".into());
        }
    }

    assert!(
        let_past.is_empty(),
        "paths that let a free workspace past 200: {let_past:#?}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
