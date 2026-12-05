//! The AI operations as an API customer meets them (#1618): with a tenant
//! key, through the same auth lattice, and with a documented refusal — never a
//! 500 — when the organization has AI switched off or no key reaches the
//! server.
//!
//! Network-free and lake-free on purpose: every refusal here is decided before
//! the lake or a model is touched, which is the property that makes it a
//! refusal rather than a failure. The calls that do reach a model are pinned by
//! `pg_ai_review`, `pg_source_analysis` and `pg_survivorship_suggest`.
//!
//! Its own file because it creates org `acme` and owns its database.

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
async fn a_tenant_key_meets_documented_refusals_when_ai_is_off_or_keyless() {
    let Some(db) = common::fresh_db("ai_public_api").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    // No deployment key: this server holds none.
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    let config_path =
        std::env::temp_dir().join(format!("er_ai_public_api_{}.yaml", std::process::id()));
    std::fs::write(&config_path, DEFAULT_YAML).unwrap();
    let (status, _) = call(
        &router,
        req(
            "POST",
            "/v1/orgs",
            "op-secret",
            &json!({ "name": "acme", "config_path": config_path.to_string_lossy() }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let mint = |role: &str| {
        let router = router.clone();
        let role = role.to_string();
        async move {
            call(
                &router,
                req(
                    "POST",
                    "/v1/orgs/acme/api-keys",
                    "op-secret",
                    &json!({ "role": role }),
                ),
            )
            .await
            .1["key"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let admin = mint("admin").await;
    let steward = mint("steward").await;
    let viewer = mint("viewer").await;
    let base = "/v1/orgs/acme/datasets/default";
    let sample = json!({ "sample": { "row_count": 2, "columns": [
        { "name": "rec_no", "fill_rate": 1.0, "distinct_ratio": 1.0, "shapes": ["9"] },
    ] } });

    // ── the lattice: a viewer may read, never ask ──────────────────────────
    for (method, path, body) in [
        ("POST", format!("{base}/reviews/r1/recommend"), json!({})),
        ("POST", format!("{base}/source-analysis"), sample.clone()),
        ("POST", format!("{base}/survivorship/suggest"), json!({})),
    ] {
        let (status, out) = call(&router, req(method, &path, &viewer, &body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {out}");
    }
    let (status, out) = call(
        &router,
        req(
            "GET",
            &format!("{base}/ai-adjudications"),
            &viewer,
            &json!(null),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a viewer reads the decisions: {out}"
    );

    // ── AI off: documented refusals, and a proposal that says why ─────────
    let (status, _) = call(
        &router,
        req(
            "PUT",
            "/v1/orgs/acme/ai-settings",
            &admin,
            &json!({ "enabled": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = call(
        &router,
        req(
            "POST",
            &format!("{base}/reviews/r1/recommend"),
            &steward,
            &json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(
        out["detail"].as_str().unwrap().contains("switched off"),
        "{out}"
    );
    let (status, out) = call(
        &router,
        req("POST", &format!("{base}/ai-review"), &admin, &json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(
        out["detail"].as_str().unwrap().contains("switched off"),
        "{out}"
    );
    let (status, out) = call(
        &router,
        req(
            "POST",
            &format!("{base}/source-analysis"),
            &steward,
            &sample,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["ai_status"], "off");
    assert_eq!(out["record_key"][0]["column"], "rec_no");

    // ── AI on, but no key reaches the server: documented too ──────────────
    let (status, _) = call(
        &router,
        req(
            "PUT",
            "/v1/orgs/acme/ai-settings",
            &admin,
            &json!({ "enabled": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = call(
        &router,
        req(
            "POST",
            &format!("{base}/reviews/r1/recommend"),
            &steward,
            &json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{out}");
    assert!(
        out["detail"].as_str().unwrap().contains("no model key"),
        "{out}"
    );
    let (status, out) = call(
        &router,
        req(
            "POST",
            &format!("{base}/source-analysis"),
            &steward,
            &sample,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["ai_status"], "no_key");

    // ── an own-key org without its forwarded key ───────────────────────────
    let (status, _) = call(
        &router,
        req(
            "PUT",
            "/v1/orgs/acme/ai-settings",
            &admin,
            &json!({ "enabled": true, "own_key": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = call(
        &router,
        req(
            "POST",
            &format!("{base}/reviews/r1/recommend"),
            &steward,
            &json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{out}");
    assert!(
        out["detail"]
            .as_str()
            .unwrap()
            .contains("its own model key"),
        "{out}"
    );

    // Nothing was metered: no call was made.
    let calls: i64 = client
        .query_one("SELECT count(*) FROM public.ai_usage_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(calls, 0);
}
