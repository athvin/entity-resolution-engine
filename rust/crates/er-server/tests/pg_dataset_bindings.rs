//! Dataset bindings (#1605) over the real Postgres backend (behind
//! `ER_TEST_PG_DSN`): sources in and destinations out, each on its own
//! cadence, with the cadence riding on the existing `schedules` machinery.
//!
//! Pinned here, in order: a dataset with three source bindings, each on its
//! own cron, and two destinations round-trips through the public API; a
//! Salesforce source's cron owns one `extract` schedule whose params name the
//! binding, and a cron destination one `deliver` schedule (#1607), which the
//! schedules API will not delete out from under it; the
//! refusals name what is wrong (an unpublished source first); another org's
//! connection and another dataset's binding are 404s; a connection a binding
//! uses can be neither retired nor stripped of that direction; a cadence
//! change retargets the schedule and removing the binding removes it; and a
//! delivery's provenance can carry the binding that produced it.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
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

async fn api_key(app: &axum::Router, org: &str, role: &str) -> String {
    let (status, body) = call(
        app,
        "POST",
        &format!("/v1/orgs/{org}/api-keys"),
        "op-secret",
        Some(json!({ "role": role })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["key"].as_str().unwrap().to_string()
}

fn s3_settings(bucket: &str) -> Value {
    json!({
        "bucket": bucket,
        "region": "us-east-1",
        "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
    })
}

#[tokio::test]
async fn a_dataset_binds_sources_and_destinations_on_their_own_cadence() {
    let Some(db) = common::fresh_db("datasetbindings").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let tmp = std::env::temp_dir().join(format!("er_bindings_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    for org in ["acme", "globex"] {
        std::fs::create_dir_all(tmp.join(org).join("drop")).unwrap();
        let (status, body) = call(
            &app,
            "POST",
            "/v1/orgs",
            "op-secret",
            Some(json!({
                "name": org,
                "config_path": tmp.join(org).join("config.yaml").to_string_lossy(),
                "drop_root": tmp.join(org).join("drop").to_string_lossy(),
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let admin = api_key(&app, "acme", "admin").await;
    let viewer = api_key(&app, "acme", "viewer").await;
    let globex = api_key(&app, "globex", "admin").await;
    let base = "/v1/orgs/acme/datasets/default/bindings";

    // A binding needs a published config: an unpublished source is refused.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(json!({
            "name": "crm",
            "instance_url": "https://acme.my.salesforce.example",
            "client_id": "k",
            "client_secret": "s",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let sf = body["id"].as_str().unwrap().to_string();
    let source_binding = |source: &str, object: &str, cadence: &str| {
        json!({
            "connection_id": &sf,
            "direction": "ingress",
            "source": source,
            "read": { "object": object },
            "cadence": cadence,
        })
    };
    let (status, body) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(source_binding("crm", "Contact", "0 * * * *")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body.to_string().contains("no published config"), "{body}");

    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/default/config/versions",
        &admin,
        Some(json!({ "yaml": DEFAULT_YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let version = body["version"].as_i64().unwrap();
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/orgs/acme/datasets/default/config/versions/{version}/publish"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let mut ids = std::collections::BTreeMap::new();
    for (name, settings, directions) in [
        ("drops", s3_settings("acme-drops"), json!(["ingress"])),
        ("results", s3_settings("acme-results"), json!(["egress"])),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            "/v1/orgs/acme/connections",
            &admin,
            Some(json!({
                "name": name, "provider": "s3", "settings": settings, "directions": directions,
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        ids.insert(name, body["id"].as_str().unwrap().to_string());
    }
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/globex/connections",
        &globex,
        Some(json!({
            "name": "theirs", "provider": "s3", "settings": s3_settings("globex-drops"),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let theirs = body["id"].as_str().unwrap().to_string();

    // ---- three sources, each on its own cron, and two destinations ----
    let (status, crm) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(source_binding("crm", "Contact", "0 * * * *")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{crm}");
    let (status, billing) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(source_binding("billing", "Account", "30 2 * * *")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{billing}");
    let (status, webforms) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(json!({
            "connection_id": ids["drops"],
            "direction": "ingress",
            "source": "webforms",
            "cadence": "*/15 * * * *",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{webforms}");
    assert_eq!(
        webforms["read"],
        json!({ "key_pattern": "{source}/*.csv" }),
        "the default key pattern"
    );
    assert!(
        webforms["schedule_id"].is_null(),
        "an S3 cadence is #1606's to act on; it owns no extract schedule"
    );
    let (status, golden) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(json!({
            "connection_id": ids["results"],
            "direction": "egress",
            "result_kinds": ["duplicates", "golden"],
            "format": "parquet",
            "trigger": "after_run",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{golden}");
    assert_eq!(
        golden["result_kinds"],
        json!(["golden", "duplicates"]),
        "canonical order"
    );
    assert_eq!(
        golden["path_template"],
        "{dataset}/{run_id}/{kind}.{format}"
    );
    let (status, lineage) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(json!({
            "connection_id": ids["results"],
            "direction": "egress",
            "result_kinds": ["lineage"],
            "format": "csv",
            "trigger": "0 3 * * *",
            "path_template": "{dataset}/lineage/{run_id}.csv",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{lineage}");

    let (status, listed) = call(&app, "GET", base, &viewer, None).await;
    assert_eq!(status, StatusCode::OK);
    let listed = listed.as_array().unwrap().clone();
    assert_eq!(listed.len(), 5, "{listed:?}");
    for created in [&crm, &billing, &webforms, &golden, &lineage] {
        let id = created["id"].as_str().unwrap();
        let (status, read) = call(&app, "GET", &format!("{base}/{id}"), &viewer, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(&read, created, "a binding reads back as it was created");
        assert!(listed.contains(created), "and is listed so");
    }

    // ---- the cadence rides on `schedules` ----
    let (_, schedules) = call(
        &app,
        "GET",
        "/v1/orgs/acme/datasets/default/schedules",
        &viewer,
        None,
    )
    .await;
    let schedules = schedules.as_array().unwrap();
    for (binding, cron, kind) in [
        (&crm, "0 * * * *", "extract"),
        (&billing, "30 2 * * *", "extract"),
        // A destination on a cron owns a `deliver` schedule (#1607).
        (&lineage, "0 3 * * *", "deliver"),
    ] {
        let owned = schedules
            .iter()
            .find(|s| s["id"] == binding["schedule_id"])
            .unwrap_or_else(|| panic!("{binding} owns a listed schedule"));
        assert_eq!(owned["kind"], kind);
        assert_eq!(owned["cron"], cron);
        assert_eq!(owned["source"], "binding");
    }
    assert_eq!(
        schedules
            .iter()
            .filter(|s| s["source"] == "binding")
            .count(),
        3,
        "one schedule per Salesforce source and per cron destination; none for S3 or an \
         after_run destination"
    );
    assert!(
        golden["schedule_id"].is_null(),
        "after_run rides the run's settle"
    );
    let crm_id = crm["id"].as_str().unwrap().to_string();
    let crm_schedule = crm["schedule_id"].as_str().unwrap().to_string();
    let params: Value = client
        .query_one(
            "SELECT params FROM public.schedules WHERE id = $1",
            &[&crm_schedule],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        params["binding_id"],
        crm_id.as_str(),
        "the jobs it enqueues name their binding"
    );
    assert_eq!(params["connection_id"], sf.as_str());
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/orgs/acme/datasets/default/schedules/{crm_schedule}"),
        &admin,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a binding's schedule goes with its binding: {body}"
    );

    // ---- refusals, each naming what is wrong ----
    for (body, expect) in [
        (source_binding("ghost", "Contact", "0 * * * *"), "'ghost'"),
        (source_binding("webforms", "Contact", "continuous"), "cron"),
        (
            source_binding("webforms", "Contact", "61 * * * *"),
            "cadence",
        ),
        (
            json!({ "connection_id": &sf, "direction": "ingress", "source": "webforms", "cadence": "0 * * * *" }),
            "read",
        ),
        (
            json!({ "connection_id": &sf, "direction": "egress", "result_kinds": ["golden"], "format": "csv", "trigger": "after_run" }),
            "writeback",
        ),
        (
            json!({ "connection_id": ids["drops"], "direction": "egress", "result_kinds": ["golden"], "format": "csv", "trigger": "after_run" }),
            "does not carry egress",
        ),
        (
            json!({ "connection_id": ids["results"], "direction": "egress", "result_kinds": ["golden", "lineage"], "format": "csv", "trigger": "after_run", "path_template": "{dataset}/{kind}.csv" }),
            "{run_id}",
        ),
        (
            json!({ "connection_id": ids["results"], "direction": "egress", "result_kinds": ["golden"], "format": "xlsx", "trigger": "after_run" }),
            "format",
        ),
        (
            json!({ "connection_id": ids["results"], "direction": "egress", "result_kinds": ["golden"], "format": "csv", "trigger": "after_run", "cadence": "0 * * * *" }),
            "source field",
        ),
        (
            json!({ "connection_id": ids["drops"], "direction": "sideways", "source": "webforms", "cadence": "continuous" }),
            "direction",
        ),
    ] {
        let (status, refused) = call(&app, "POST", base, &admin, Some(body.clone())).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body} → {refused}"
        );
        assert!(
            refused.to_string().contains(expect),
            "{body} should say {expect:?}: {refused}"
        );
    }
    let (status, _) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(source_binding("crm", "Lead", "0 * * * *")),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "one binding feeds a source");

    // ---- isolation ----
    let (status, _) = call(&app, "POST", base, &admin, Some(json!({
        "connection_id": theirs, "direction": "ingress", "source": "webforms", "cadence": "continuous",
    })))
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "another org's connection does not exist here"
    );
    let (status, _) = call(&app, "GET", base, &globex, None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "another org's key: the cross-org 404"
    );
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    assert!(
        pg::create_dataset_byo(
            &client,
            &org_id,
            "accounts",
            None,
            "account",
            "/configs/accounts.yaml",
            &json!({ "ER_CONFIG_PATH": "/configs/accounts.yaml" }),
            None,
            None,
            None,
        )
        .await
        .unwrap()
    );
    for method in ["GET", "DELETE"] {
        let (status, body) = call(
            &app,
            method,
            &format!("/v1/orgs/acme/datasets/accounts/bindings/{crm_id}"),
            &admin,
            None,
        )
        .await;
        if method == "GET" {
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "another dataset's binding: {body}"
            );
        } else {
            assert_eq!(
                body["deleted"], false,
                "and it cannot be removed from there: {body}"
            );
        }
    }
    let (status, _) = call(
        &app,
        "POST",
        base,
        &viewer,
        Some(source_binding("webforms", "Lead", "0 * * * *")),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a viewer reads, never binds");

    // ---- the connection is pinned by what uses it ----
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/orgs/acme/connections/{sf}"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body.to_string().contains(&crm_id) && !body.to_string().contains(&crm_schedule),
        "the 409 names the binding, not its schedule a second time: {body}"
    );
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/orgs/acme/connections/{}", ids["results"]),
        &admin,
        Some(json!({ "directions": ["ingress"] })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "dropping egress under two destinations: {body}"
    );

    // ---- a cadence change retargets the schedule it owns ----
    let (status, patched) = call(
        &app,
        "PATCH",
        &format!("{base}/{crm_id}"),
        &admin,
        Some(json!({ "cadence": "15 4 * * 1" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(
        patched["schedule_id"],
        crm_schedule.as_str(),
        "the same schedule, retargeted"
    );
    let cron: String = client
        .query_one(
            "SELECT cron FROM public.schedules WHERE id = $1",
            &[&crm_schedule],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(cron, "15 4 * * 1");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("{base}/{crm_id}"),
        &admin,
        Some(json!({ "format": "csv" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a destination field on a source: {body}"
    );

    // ---- a delivery's provenance names the binding that produced it ----
    let ds = pg::get_dataset(&client, &org_id, "default")
        .await
        .unwrap()
        .unwrap()
        .id;
    pg::record_provenance(
        &client,
        &pg::DeliveryProvenance {
            org_id: &org_id,
            dataset_id: &ds,
            run_id: "run-1",
            delivery_id: "delivery-1",
            source: "crm",
            connection_id: &sf,
            object: "Contact",
            dataset_binding_id: Some(&crm_id),
            delivery_sha256: "d",
            source_sha256: "s",
        },
    )
    .await
    .unwrap();
    let recorded =
        er_entities::source_delivery_provenance::read::by_runs(&client, &org_id, &ds, "run-1")
            .await
            .unwrap();
    assert_eq!(
        recorded[0].dataset_binding_id.as_deref(),
        Some(crm_id.as_str())
    );

    // ---- removing the binding removes its schedule ----
    let (status, body) = call(&app, "DELETE", &format!("{base}/{crm_id}"), &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["deleted"], true);
    let left: i64 = client
        .query_one(
            "SELECT count(*) FROM public.schedules WHERE id = $1",
            &[&crm_schedule],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        left, 0,
        "no second scheduler keeps firing for a removed binding"
    );
    let (status, _) = call(&app, "GET", &format!("{base}/{crm_id}"), &viewer, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, again) = call(&app, "DELETE", &format!("{base}/{crm_id}"), &admin, None).await;
    assert_eq!(again["deleted"], false, "idempotent");
    let (_, listed) = call(&app, "GET", base, &viewer, None).await;
    assert_eq!(listed.as_array().unwrap().len(), 4);

    let _ = std::fs::remove_dir_all(&tmp);
}
