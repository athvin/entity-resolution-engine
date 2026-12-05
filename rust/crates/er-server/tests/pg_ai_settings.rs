//! The org's AI switch (#1613), behind `ER_TEST_PG_DSN`.
//!
//! What these assertions pin down:
//!   * an org that has never chosen INHERITS — the switch reads on, with no
//!     model, and says `configured: false` so the web app can tell a choice
//!     from a default;
//!   * the role ladder — any member reads it (a steward needs to know why the
//!     assistant refuses), only an admin writes it;
//!   * a write replaces the whole choice and is audited, and turning it off is
//!     a row every AI path reads — the job that judges a run's grey band reads
//!     this same row through `pg::ai_settings`;
//!   * a cross-org caller learns nothing (404), as everywhere else.
//!
//! Run with e.g.
//!   ER_TEST_PG_DSN='host=localhost port=5466 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_ai_settings

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;

const DEFAULT_YAML: &str = include_str!("../../er-config/tests/fixtures/default.yaml");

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
async fn the_org_ai_switch_is_one_row_every_ai_path_reads() {
    let Some(db) = common::fresh_db("ai_settings").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    let config_path =
        std::env::temp_dir().join(format!("er_ai_settings_{}.yaml", std::process::id()));
    std::fs::write(&config_path, DEFAULT_YAML).unwrap();
    for name in ["acme", "other"] {
        let resp = app
            .clone()
            .oneshot(req(
                "POST",
                "/v1/orgs",
                "op-secret",
                Body::from(
                    serde_json::json!({
                        "name": name,
                        "config_path": config_path.to_string_lossy(),
                    })
                    .to_string(),
                ),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
    }
    let key = |org: &str, role: &str| {
        let app = app.clone();
        let uri = format!("/v1/orgs/{org}/api-keys");
        let role = role.to_string();
        async move {
            let resp = app
                .oneshot(req(
                    "POST",
                    &uri,
                    "op-secret",
                    Body::from(serde_json::json!({ "role": role }).to_string()),
                ))
                .await
                .unwrap();
            json_body(resp).await["key"].as_str().unwrap().to_string()
        }
    };
    let admin = key("acme", "admin").await;
    let steward = key("acme", "steward").await;
    let viewer = key("acme", "viewer").await;
    let other_admin = key("other", "admin").await;

    let get = |bearer: &str| {
        let app = app.clone();
        let bearer = bearer.to_string();
        async move {
            app.oneshot(req(
                "GET",
                "/v1/orgs/acme/ai-settings",
                &bearer,
                Body::empty(),
            ))
            .await
            .unwrap()
        }
    };
    let put = |bearer: &str, body: serde_json::Value| {
        let app = app.clone();
        let bearer = bearer.to_string();
        async move {
            app.oneshot(req(
                "PUT",
                "/v1/orgs/acme/ai-settings",
                &bearer,
                Body::from(body.to_string()),
            ))
            .await
            .unwrap()
        }
    };

    // ---- phase 1: never chosen is inherited, and says so ------------------
    let resp = get(&viewer).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let inherited = json_body(resp).await;
    assert_eq!(inherited["enabled"], true, "{inherited}");
    assert_eq!(inherited["configured"], false, "{inherited}");
    assert_eq!(inherited["own_key"], false, "{inherited}");
    assert!(inherited["model"].is_null(), "{inherited}");
    assert!(inherited["updated_by"].is_null(), "{inherited}");

    // ---- phase 2: the role ladder -----------------------------------------
    let off = serde_json::json!({ "enabled": false, "model": null, "own_key": false });
    assert_eq!(
        put(&viewer, off.clone()).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        put(&steward, off.clone()).await.status(),
        StatusCode::FORBIDDEN
    );
    // Another org's admin learns nothing about this one.
    assert_eq!(
        put(&other_admin, off.clone()).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&other_admin).await.status(), StatusCode::NOT_FOUND);

    // ---- phase 3: an admin's write replaces the choice and is audited -----
    let resp = put(
        &admin,
        serde_json::json!({ "enabled": true, "model": "  claude-opus-5-5  ", "own_key": true }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let chosen = json_body(resp).await;
    assert_eq!(chosen["enabled"], true, "{chosen}");
    assert_eq!(
        chosen["model"], "claude-opus-5-5",
        "the id is trimmed: {chosen}"
    );
    assert_eq!(chosen["own_key"], true, "{chosen}");
    assert_eq!(chosen["configured"], true, "{chosen}");
    assert!(
        chosen["updated_by"].as_str().is_some_and(|a| !a.is_empty()),
        "{chosen}"
    );
    assert!(chosen["updated_at"].as_str().is_some(), "{chosen}");

    // A second write REPLACES: model back to the default, own key gone, off.
    let resp = put(&admin, off.clone()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let read = json_body(get(&steward).await).await;
    assert_eq!(read["enabled"], false, "{read}");
    assert!(read["model"].is_null(), "{read}");
    assert_eq!(read["own_key"], false, "{read}");
    assert_eq!(read["configured"], true, "{read}");

    // The row the unattended job reads is the same one.
    let org_id = pg::get_org(&client, "acme").await.unwrap().unwrap().id;
    let settings = pg::ai_settings(&client, &org_id).await.unwrap();
    assert!(!settings.enabled && settings.configured);
    // And an org that never chose still inherits, untouched by acme's write.
    let other_id = pg::get_org(&client, "other").await.unwrap().unwrap().id;
    assert_eq!(
        pg::ai_settings(&client, &other_id).await.unwrap(),
        pg::AiSettings::inherited()
    );

    let audit: Vec<String> = client
        .query(
            "SELECT action FROM public.audit_log WHERE org = 'acme' AND action = 'org.ai_settings'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect();
    assert_eq!(audit.len(), 2, "both writes are audited: {audit:?}");

    // ---- phase 4: a malformed write is refused before anything is stored --
    for bad in [
        serde_json::json!({ "enabled": true, "model": "   " }),
        serde_json::json!({ "enabled": true, "model": "m".repeat(201) }),
        serde_json::json!({ "enabled": true, "key": "sk-ant" }),
        serde_json::json!({ "model": "claude-opus-5-5" }),
    ] {
        let status = put(&admin, bad.clone()).await.status();
        assert!(
            status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::BAD_REQUEST,
            "{bad} answered {status}"
        );
    }
    let unchanged = json_body(get(&viewer).await).await;
    assert_eq!(unchanged["enabled"], false, "{unchanged}");

    let _ = std::fs::remove_file(&config_path);
}
