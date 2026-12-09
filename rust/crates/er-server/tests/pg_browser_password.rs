//! Password sign-in on the Rust browser surface, including the previous session adapter.
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, browser_api, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

// The synthetic password was hashed by the existing Node binding.
const ORIGINAL: &str = "$argon2id$v=19$m=19456,t=2,p=1$1srwpB7bYK6unz5FCJJRsw$TI3fTgDSOdfmDmVuvBrQ9xQKCV2/fCG5id5cIQ3GBF0";

#[tokio::test]
async fn static_password_form_uses_a_browser_cookie_and_a_rust_return_path() {
    let Some(db) = common::fresh_db("browser_password").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.execute("INSERT INTO erweb.users (id,email,display_name,password_hash) VALUES ('member','member@example.test','Member',$1)",&[&ORIGINAL]).await.unwrap();
    client
        .batch_execute(
            "INSERT INTO erweb.org_members(user_id,org,role) VALUES ('member','alpha','admin');",
        )
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    std::fs::write(dir.path().join("login.html"), "<main>Sign in</main>").unwrap();
    let state = AppState::with_pg("operator-test".into(), db.dsn().into());
    let legacy = app(state.clone());
    let browser = browser_api::app(
        state,
        dir.path(),
        browser_api::BrowserConfig {
            origin: "https://example.test".into(),
            asset_dir: None,
            insecure_cookies: false,
            tours: false,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap();
    let page = browser
        .clone()
        .oneshot(
            Request::builder()
                .uri("/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(page.headers()[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(
        to_bytes(page.into_body(), 8192).await.unwrap(),
        &b"<main>Sign in</main>"[..]
    );
    let submit = |origin, next| {
        browser.clone().oneshot(Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"email":"member@example.test","password":"fixture-password-1871","next":next}).to_string())).unwrap())
    };
    let refused = submit("https://elsewhere.example", "/alpha").await.unwrap();
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(!refused.headers().contains_key(header::SET_COOKIE));
    for (next, expected) in [
        (
            "/alpha/settings/usage?tab=plan#limits",
            "/alpha/settings/usage?tab=plan#limits",
        ),
        ("https://elsewhere.example/", "/alpha"),
    ] {
        let signed_in = submit("https://example.test", next).await.unwrap();
        assert_eq!(signed_in.status(), StatusCode::OK);
        let cookie = signed_in.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .to_owned();
        let (session, options) = cookie.split_once(';').unwrap();
        assert_eq!(
            options,
            " Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000; Secure"
        );
        let token = session.strip_prefix("er_session=").unwrap();
        let body: Value =
            serde_json::from_slice(&to_bytes(signed_in.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(
            body,
            json!({"ok":true,"redirect":expected,"returnPathChecked":true})
        );
        let old_context = legacy
            .clone()
            .oneshot(
                Request::get("/internal/web/session")
                    .header(header::AUTHORIZATION, format!("Session {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(old_context.status(), StatusCode::OK);
        let old_context: Value =
            serde_json::from_slice(&to_bytes(old_context.into_body(), 8192).await.unwrap())
                .unwrap();
        assert_eq!(old_context["user"]["id"], "member");
        let context = browser
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/app-api/auth/session")
                    .header(header::COOKIE, session)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(context.status(), StatusCode::OK);
    }
}
