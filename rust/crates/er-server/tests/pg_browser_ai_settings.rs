//! Exercise the normal browser router against PostgreSQL and a local model endpoint.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::{Json, Router, routing::post};
use er_server::{AppState, browser_api, pg};
use serde_json::{Value, json};
use tokio::sync::{Mutex, Notify};
use tower::ServiceExt;

use crate::common;

const ORIGIN: &str = "https://example.test";
const SETTINGS: &str = "/api/orgs/alpha/ai-settings";

#[derive(Default)]
struct ModelStub {
    models: Mutex<Vec<String>>,
    verification_started: Notify,
    finish_verification: Notify,
}

async fn model(
    State(stub): State<Arc<ModelStub>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    assert_eq!(headers["x-api-key"], "fixture-deployment-model-key");
    assert_eq!(body["max_tokens"], 1);
    assert_eq!(
        body["messages"],
        json!([{"role": "user", "content": "ping"}])
    );
    let model = body["model"].as_str().unwrap();
    stub.models.lock().await.push(model.to_owned());
    match model {
        "fixture-refused" => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"type":"error","error":{"type":"invalid_request_error"}})),
            );
        }
        "fixture-slow" => {
            stub.verification_started.notify_one();
            stub.finish_verification.notified().await;
        }
        _ => {}
    }
    (
        StatusCode::OK,
        Json(json!({"type":"message", "model":model, "stop_reason":"max_tokens"})),
    )
}

async fn request(
    router: &Router,
    method: Method,
    path: &str,
    session: Option<&str>,
    same_origin: bool,
    value: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(session) = session {
        builder = builder.header(header::COOKIE, format!("er_session={session}"));
    }
    if same_origin {
        builder = builder.header(header::ORIGIN, ORIGIN);
    }
    let response = router
        .clone()
        .oneshot(
            builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn save(router: &Router, actor: &str, body: Value) -> (StatusCode, Value) {
    request(router, Method::PUT, SETTINGS, Some(actor), true, body).await
}

async fn load(router: &Router, path: &str, actor: Option<&str>) -> (StatusCode, Value) {
    request(router, Method::GET, path, actor, false, Value::Null).await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn browser_settings_verify_the_saved_choice_and_refuse_a_stale_verification() {
    let Some(db) = common::fresh_db("browser_ai_settings").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.orgs (id,name,config_path) VALUES
                 ('alpha-id','alpha','/fixture/alpha'),('beta-id','beta','/fixture/beta');
             INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES
                 ('admin','admin@example.test','Admin',false),
                 ('viewer','viewer@example.test','Viewer',false),
                 ('staff','staff@example.test','Staff',true);
             INSERT INTO erweb.org_members (user_id,org,role) VALUES
                 ('admin','alpha','admin'),('viewer','alpha','viewer'),('admin','beta','admin');
             INSERT INTO erweb.org_ai_settings (org,enabled,model,updated_by)
                 VALUES ('beta',false,'fixture-legacy','former@example.test');",
        )
        .await
        .unwrap();
    for (session, user) in [("admin", "admin"), ("viewer", "viewer"), ("staff", "staff")] {
        client
            .execute(
                "INSERT INTO erweb.sessions(id,user_id,token_hash,expires_at)
                 VALUES ($1,$2,$3,now()+interval '1 hour')",
                &[&session, &user, &pg::hash_secret(session)],
            )
            .await
            .unwrap();
    }
    client
        .batch_execute(
            "UPDATE erweb.sessions SET impersonating_org='alpha',impersonated_role='viewer',
             impersonation_expires_at=now()+interval '1 hour' WHERE id='staff'",
        )
        .await
        .unwrap();

    let provider = Arc::new(ModelStub::default());
    let listen = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model_url = format!("http://{}", listen.local_addr().unwrap());
    let provider_router = Router::new()
        .route("/v1/messages", post(model))
        .with_state(provider.clone());
    let mock = tokio::spawn(async move { axum::serve(listen, provider_router).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let state = AppState::with_pg("fixture-operator".to_owned(), db.dsn().to_owned())
        .with_web_vault("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
        .unwrap()
        .with_web_ai(|key| match key {
            "ANTHROPIC_API_KEY" => Some("fixture-deployment-model-key".into()),
            "ANTHROPIC_BASE_URL" => Some(model_url.clone()),
            "ERWEB_ASSISTANT_MODEL" => Some("fixture-default".into()),
            _ => None,
        });
    let router = browser_api::app(
        state,
        dir.path(),
        browser_api::BrowserConfig {
            asset_dir: None,
            origin: ORIGIN.into(),
            insecure_cookies: false,
            tours: false,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap();

    assert_eq!(
        load(&router, SETTINGS, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let inherited = load(&router, SETTINGS, Some("viewer")).await;
    assert_eq!(inherited.0, StatusCode::OK);
    assert_eq!(inherited.1["configured"], false);
    assert_eq!(inherited.1["enabled"], true);
    let copied = load(&router, "/api/orgs/beta/ai-settings", Some("admin")).await;
    assert_eq!(copied.1["enabled"], false);
    assert_eq!(copied.1["model"], "fixture-legacy");
    assert_eq!(copied.1["updated_by"], "former@example.test");
    assert!(
        pg::ai_settings(&client, "beta-id")
            .await
            .unwrap()
            .configured
    );
    assert_eq!(
        save(&router, "staff", json!({"enabled":false})).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        load(&router, "/api/orgs/beta/ai-settings", Some("staff"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &router,
            Method::PUT,
            SETTINGS,
            Some("admin"),
            false,
            json!({"enabled":false})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    let disabled = save(
        &router,
        "admin",
        json!({"enabled":false,"model":"saved-model","api_key":"fixture-private-tenant-key"}),
    )
    .await;
    assert_eq!(disabled.0, StatusCode::OK, "{:?}", disabled.1);
    assert_eq!(disabled.1["key_set"], true);
    assert!(
        !disabled
            .1
            .to_string()
            .contains("fixture-private-tenant-key")
    );
    let preserved = save(&router, "admin", json!({"enabled":false})).await.1;
    assert_eq!(preserved["model"], "saved-model");
    assert_eq!(preserved["key_set_at"], disabled.1["key_set_at"]);
    assert!(provider.models.lock().await.is_empty());

    let refused = save(
        &router,
        "admin",
        json!({"enabled":true,"model":"fixture-refused","api_key":null}),
    )
    .await;
    assert_eq!(refused.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(load(&router, SETTINGS, Some("admin")).await.1, preserved);
    let accepted = save(
        &router,
        "admin",
        json!({"enabled":true,"model":null,"api_key":null}),
    )
    .await;
    assert_eq!(accepted.0, StatusCode::OK, "{:?}", accepted.1);
    assert_eq!(accepted.1["model"], Value::Null);
    assert_eq!(accepted.1["key_set_at"], Value::Null);
    assert_eq!(
        &*provider.models.lock().await,
        &["fixture-refused", "fixture-default"]
    );

    let staged = router.clone();
    let pending = tokio::spawn(async move {
        save(
            &staged,
            "admin",
            json!({"enabled":true,"model":"fixture-slow"}),
        )
        .await
    });
    tokio::time::timeout(
        Duration::from_secs(5),
        provider.verification_started.notified(),
    )
    .await
    .unwrap();
    let winner = save(
        &router,
        "admin",
        json!({"enabled":false,"model":"fixture-winner"}),
    )
    .await;
    provider.finish_verification.notify_one();
    assert_eq!(winner.0, StatusCode::OK);
    assert_eq!(pending.await.unwrap().0, StatusCode::CONFLICT);
    assert_eq!(load(&router, SETTINGS, Some("admin")).await.1, winner.1);
    let audit_count: i64 = client.query_one("SELECT count(*) FROM erweb.audit WHERE user_id='admin' AND acting_org='alpha' AND action='org.ai_settings'", &[]).await.unwrap().get(0);
    assert_eq!(audit_count, 4);
    mock.abort();
}
