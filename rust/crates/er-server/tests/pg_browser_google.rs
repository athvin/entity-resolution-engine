//! OAuth cookie and session compatibility between browser adapters.
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    routing::{get, post as post_route},
};
use er_server::{AppState, app, browser_api, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const TEST_SECRET: &str = "browser-google-test-only-cookie-secret";

#[tokio::test]
async fn rust_browser_finishes_a_google_attempt_started_by_the_website_adapter() {
    let Some(db) = common::fresh_db("browser_google").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute("INSERT INTO erweb.users (id,email,display_name) VALUES ('member','member@example.test','Member');
        INSERT INTO erweb.org_members (user_id,org,role) VALUES ('member','alpha','admin');
        INSERT INTO erweb.identities (id,user_id,provider,subject,email_at_link,created_at)
          VALUES ('identity','member','google','member-subject','member@example.test',now());").await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", listener.local_addr().unwrap());
    let provider_metadata = json!({
        "issuer":issuer,
        "authorization_endpoint":format!("{issuer}/authorize"),
        "token_endpoint":format!("{issuer}/token"),
        "jwks_uri":format!("{issuer}/jwks"),
    });
    let nonce = std::sync::Arc::new(tokio::sync::OnceCell::<String>::new());
    let pending_nonce = nonce.clone();
    let token_issuer = issuer.clone();
    let provider = Router::new()
        .route("/.well-known/openid-configuration", get(move || async move { Json(provider_metadata) }))
        .route("/jwks", get(|| async {
            Json(serde_json::from_str::<Value>(include_str!("../testdata/sa_token_test_jwks.json")).unwrap())
        }))
        .route("/token", post_route(move || async move {
            let now = chrono::Utc::now().timestamp();
            let mut jwt_header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
            jwt_header.kid = Some("test-kid-1".to_owned());
            let claims = json!({
                "iss": token_issuer, "aud": "test-provider-client", "sub": "member-subject",
                "nonce": pending_nonce.get().unwrap(), "iat": now, "exp": now + 360,
                "email": "member@example.test", "email_verified": true,
            });
            let key = jsonwebtoken::EncodingKey::from_rsa_pem(include_bytes!("../testdata/sa_token_test_rsa.pem")).unwrap();
            let token = jsonwebtoken::encode(&jwt_header, &claims, &key).unwrap();
            Json(json!({"access_token":"fixture-access", "token_type":"Bearer", "id_token":token}))
        }));
    let server = tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });
    let state =
        AppState::with_pg("operator-test".into(), db.dsn().into()).with_web_signin(|name| {
            Some(
                match name {
                    "ERWEB_GOOGLE_SSO_ENABLED" | "ERWEB_SELF_SERVE_SIGNUP_ENABLED" => "1",
                    "ERWEB_SESSION_SECRET" => TEST_SECRET,
                    "ERWEB_PUBLIC_BASE_URL" => "https://example.test",
                    "ERWEB_OIDC_GOOGLE_CLIENT_ID" => "test-provider-client",
                    "ERWEB_OIDC_GOOGLE_CLIENT_SECRET" => "test-provider-secret",
                    "ERWEB_OIDC_GOOGLE_ISSUER" => &issuer,
                    _ => return None,
                }
                .into(),
            )
        });
    let legacy = app(state.clone());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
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

    let options = browser
        .clone()
        .oneshot(
            Request::get("/app-api/auth/sign-in-options")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(options.status(), StatusCode::OK);
    let options: Value =
        serde_json::from_slice(&to_bytes(options.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(
        options,
        json!({"providers":[{"id":"google","label":"Google"}],"signupEnabled":true})
    );

    let browser_start = browser
        .clone()
        .oneshot(
            Request::get("/api/auth/sso/google/start?next=%2Falpha%2Fsettings%2Fusage")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(browser_start.status(), StatusCode::FOUND);
    let attempt = browser_start.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap();
    let (cookie, options) = attempt.split_once(';').unwrap();
    assert!(
        cookie
            .strip_prefix("er_sso_google=")
            .is_some_and(|value| !value.is_empty())
    );
    assert_eq!(
        options,
        " Path=/api/auth/sso; HttpOnly; SameSite=Lax; Max-Age=600; Secure"
    );
    let redirect =
        reqwest::Url::parse(browser_start.headers()[header::LOCATION].to_str().unwrap()).unwrap();
    assert_eq!(redirect.origin().ascii_serialization(), issuer);

    // Next.js puts this sealed attempt from the private endpoint in the cookie.
    let start = legacy
        .oneshot(
            Request::post("/internal/web/sso/google/start")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"next":"/alpha/settings/usage"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start.status(), StatusCode::OK);
    let start: Value =
        serde_json::from_slice(&to_bytes(start.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(start["status"], 302);
    let attempt = start["attempt"].as_str().unwrap();
    let authorize = reqwest::Url::parse(start["location"].as_str().unwrap()).unwrap();
    let params: std::collections::HashMap<_, _> = authorize.query_pairs().into_owned().collect();
    assert_eq!(
        params["redirect_uri"],
        "https://example.test/api/auth/sso/google/callback"
    );
    assert_eq!(params["code_challenge_method"], "S256");
    nonce.set(params["nonce"].clone()).unwrap();

    let mut callback = reqwest::Url::parse(&params["redirect_uri"]).unwrap();
    callback
        .query_pairs_mut()
        .append_pair("code", "fixture-code")
        .append_pair("state", &params["state"]);
    let reply = browser
        .clone()
        .oneshot(
            Request::get(callback.as_str())
                .header(header::COOKIE, format!("er_sso_google={attempt}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::SEE_OTHER);
    assert_eq!(reply.headers()[header::LOCATION], "/alpha/settings/usage");
    let cookies: Vec<_> = reply
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert!(cookies.contains(
        &"er_sso_google=; Path=/api/auth/sso; HttpOnly; SameSite=Lax; Max-Age=0; Secure"
    ));
    assert!(
        cookies
            .contains(&"er_pending_identity=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure")
    );
    let session = cookies
        .iter()
        .find(|value| value.starts_with("er_session="))
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let context = browser
        .oneshot(
            Request::get("/app-api/auth/session")
                .header(header::COOKIE, session)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(context.status(), StatusCode::OK);
    let context: Value =
        serde_json::from_slice(&to_bytes(context.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(context["user"]["id"], "member");
    server.abort();
}
