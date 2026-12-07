//! Schedules CRUD over the real Postgres backend (behind `ER_TEST_PG_DSN`):
//! create (kind + cron validation), list, enable/disable (config-owned refuse),
//! delete, and the admin role boundary — through the HTTP surface — and (#1648)
//! that the list says what each Salesforce pull pulls without ever serving a
//! stored key no job reads. Run with e.g.
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=er password=er dbname=er' \
//!     cargo test -p er-server --test pg_schedules

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;

fn req(method: &str, uri: &str, bearer: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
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
async fn schedules_crud_and_role_boundary() {
    let Some(db) = common::fresh_db("schedules").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/configs/acme.yaml")
        .await
        .unwrap();
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    // create: valid kind + cron -> 201.
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/schedules",
            "op-secret",
            Body::from(r#"{"kind":"run_all_full","cron":"0 3 * * *"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = json_body(resp).await;
    let schedule_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["kind"], "run_all_full");

    // bad kind / bad cron -> 422.
    for body in [
        r#"{"kind":"nope","cron":"0 3 * * *"}"#,
        r#"{"kind":"run_all_full","cron":"not a cron"}"#,
    ] {
        let resp = app
            .clone()
            .oneshot(req(
                "POST",
                "/v1/orgs/acme/datasets/default/schedules",
                "op-secret",
                Body::from(body),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    // list: the one schedule, api-sourced, enabled.
    let resp = app
        .clone()
        .oneshot(req(
            "GET",
            "/v1/orgs/acme/datasets/default/schedules",
            "op-secret",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list = json_body(resp).await;
    let arr = list.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["source"], "api");
    assert_eq!(arr[0]["enabled"], true);

    // disable it.
    let resp = app
        .clone()
        .oneshot(req(
            "PATCH",
            &format!("/v1/orgs/acme/datasets/default/schedules/{schedule_id}"),
            "op-secret",
            Body::from(r#"{"enabled":false}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["enabled"], false);

    // patch an unknown schedule -> 409.
    let resp = app
        .clone()
        .oneshot(req(
            "PATCH",
            "/v1/orgs/acme/datasets/default/schedules/does-not-exist",
            "op-secret",
            Body::from(r#"{"enabled":true}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // delete (idempotent: second delete reports deleted=false).
    let resp = app
        .clone()
        .oneshot(req(
            "DELETE",
            &format!("/v1/orgs/acme/datasets/default/schedules/{schedule_id}"),
            "op-secret",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["deleted"], true);
    let resp = app
        .clone()
        .oneshot(req(
            "DELETE",
            &format!("/v1/orgs/acme/datasets/default/schedules/{schedule_id}"),
            "op-secret",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(json_body(resp).await["deleted"], false);

    // Role boundary: a viewer key lists but cannot create (admin).
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/api-keys",
            "op-secret",
            Body::from(r#"{"role":"viewer"}"#),
        ))
        .await
        .unwrap();
    let viewer_key = json_body(resp).await["key"].as_str().unwrap().to_string();
    let resp = app
        .clone()
        .oneshot(req(
            "GET",
            "/v1/orgs/acme/datasets/default/schedules",
            &viewer_key,
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/schedules",
            &viewer_key,
            Body::from(r#"{"kind":"run_all_full","cron":"0 3 * * *"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // #1648: two Salesforce pulls on one dataset read differently, because
    // the list says what each pulls. The params are served through the
    // kind's allowlist: a key no job reads — here a secret an admin stored
    // where it does not belong — never reaches a viewer.
    for (object, extra) in [
        ("Account", serde_json::json!({})),
        ("Contact", serde_json::json!({ "client_secret": "hunter2" })),
    ] {
        let mut params = serde_json::json!({
            "connection_id": "01jmconn000000000000000001",
            "object": object,
            "source": "crm",
            "mode": "incremental",
        });
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let resp = app
            .clone()
            .oneshot(req(
                "POST",
                "/v1/orgs/acme/datasets/default/schedules",
                "op-secret",
                Body::from(
                    serde_json::json!({ "kind": "extract", "cron": "0 2 * * *", "params": params })
                        .to_string(),
                ),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED, "{object}");
    }
    let resp = app
        .oneshot(req(
            "GET",
            "/v1/orgs/acme/datasets/default/schedules",
            &viewer_key,
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list = json_body(resp).await;
    let pulls: Vec<&serde_json::Value> = list
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "extract")
        .collect();
    assert_eq!(pulls.len(), 2, "{list}");
    let objects: Vec<&str> = pulls
        .iter()
        .map(|s| s["params"]["object"].as_str().unwrap())
        .collect();
    assert_eq!(objects, ["Account", "Contact"], "oldest first: {list}");
    for pull in &pulls {
        assert_eq!(pull["params"]["source"], "crm", "{pull}");
        assert_eq!(
            pull["params"]["connection_id"], "01jmconn000000000000000001",
            "{pull}"
        );
        assert_eq!(pull["params"]["mode"], "incremental", "{pull}");
    }
    assert!(
        !list.to_string().contains("hunter2") && !list.to_string().contains("client_secret"),
        "a stored key no job reads must not be served: {list}"
    );
    // Every row carries params, even a kind whose job reads none.
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|s| s["params"].is_object()),
        "{list}"
    );
}
