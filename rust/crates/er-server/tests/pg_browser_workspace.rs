//! A tenant created after the static build opens the same shell and reads its
//! own allowance using an existing browser session.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use er_server::{AppState, browser_api, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

async fn request(
    router: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = Request::builder().method(method).uri(path);
    for (key, value) in headers {
        request = request.header(*key, *value);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    (
        parts.status,
        parts.headers,
        to_bytes(body, 65536).await.unwrap().to_vec(),
    )
}

#[tokio::test]
async fn existing_cookie_scopes_static_workspace_reads_and_logout() {
    let Some(db) = common::fresh_db("browser_usage").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    let site = tempfile::tempdir().unwrap();
    std::fs::write(site.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let state = AppState::with_pg("test-operator".into(), db.dsn().into());
    let app = browser_api::app(
        state,
        site.path(),
        browser_api::BrowserConfig {
            asset_dir: None,
            origin: "https://example.test".into(),
            insecure_cookies: false,
            tours: true,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap();
    pg::ensure_org(&client, "blue", "test.yaml").await.unwrap();
    pg::set_record_allowance(&client, "blue", Some(200), Some("free"))
        .await
        .unwrap();
    client.batch_execute("INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES ('ada','ada@example.test','Ada',false),('staff','staff@example.test','Sam',true);
        INSERT INTO erweb.org_members (user_id,org,role) VALUES ('ada','blue','viewer')").await.unwrap();
    for user in ["ada", "staff"] {
        client.execute("INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')", &[&user,&pg::hash_secret(user)]).await.unwrap();
    }
    let viewer = [("cookie", "other=one; er_session=ada")];
    let (status, headers, body) = request(&app, "GET", "/blue/settings/usage", &viewer).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(body, b"<main>Workspace</main>");
    let (_, headers, _) = request(&app, "GET", "/blue/default/sources/new", &[]).await;
    assert_eq!(
        headers[header::LOCATION],
        "/login?next=%2Fblue%2Fdefault%2Fsources%2Fnew"
    );
    let (status, headers, body) = request(&app, "GET", "/blue/default/sources", &viewer).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(body, b"<main>Workspace</main>");
    // The legacy same-origin API still belongs to the web app. Even on the
    // migrated prefix, listing datasets does not expose the dataset mutation.
    assert_eq!(
        request(&app, "GET", "/api/orgs/blue/record-usage", &viewer)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&app, "POST", "/app-api/orgs/blue/datasets", &viewer)
            .await
            .0,
        StatusCode::METHOD_NOT_ALLOWED
    );
    let (status, _, body) =
        request(&app, "GET", "/app-api/orgs/blue/datasets/default", &viewer).await;
    assert_eq!(status, StatusCode::OK);
    let dataset: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(dataset["name"], "default");
    let (_, _, body) = request(
        &app,
        "POST",
        "/app-api/orgs/blue/datasets/default/sources/mapping",
        &viewer,
    )
    .await;
    let error: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(error["code"], "forbidden");
    let (status, _, body) = request(&app, "GET", "/app-api/orgs/blue/record-usage", &viewer).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let usage: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(usage["allowance"], 200);
    assert_eq!(usage["unit"], "records");
    let (status, _, body) =
        request(&app, "GET", "/app-api/orgs/blue/browser-context", &viewer).await;
    assert_eq!(status, StatusCode::OK);
    let context: Value = serde_json::from_slice(&body).unwrap();
    assert!(context.get("sessionId").is_none());
    assert_eq!(context["tours"], json!({"enabled":true,"fixtures":false}));
    assert_eq!(
        context["memberships"],
        json!([{"org":"blue","role":"viewer"}])
    );
    for path in [
        "/red/settings/usage",
        "/app-api/orgs/red/record-usage",
        "/app-api/orgs/red/datasets",
        "/app-api/orgs/red/datasets/default/sources",
        "/app-api/orgs/red/datasets/default/imports/receipts",
        "/internal/web/session",
    ] {
        assert_eq!(
            request(&app, "GET", path, &viewer).await.0,
            StatusCode::NOT_FOUND
        );
    }
    let (_, headers, _) = request(&app, "GET", "/blue/settings/usage", &[]).await;
    assert_eq!(
        headers[header::LOCATION],
        "/login?next=%2Fblue%2Fsettings%2Fusage"
    );
    assert_eq!(
        request(
            &app,
            "GET",
            "/app-api/auth/session",
            &[("authorization", "Bearer test-operator")]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    client.batch_execute("UPDATE erweb.sessions SET impersonating_org='blue',impersonated_role='viewer',impersonation_expires_at=now()+interval '1 hour' WHERE id='staff'").await.unwrap();
    let staff = [("cookie", "er_session=staff")];
    assert_eq!(
        request(&app, "GET", "/app-api/orgs/red/browser-context", &staff)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&app, "GET", "/red/settings/usage", &staff).await.1[header::LOCATION],
        "/blue"
    );
    assert_eq!(
        request(&app, "GET", "/blue/settings/usage", &staff).await.0,
        StatusCode::OK
    );
    assert_eq!(
        request(&app, "POST", "/app-api/auth/logout", &viewer)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (_, headers, _) = request(
        &app,
        "POST",
        "/app-api/auth/logout",
        &[viewer[0], ("origin", "https://example.test")],
    )
    .await;
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    assert_eq!(
        request(&app, "GET", "/app-api/auth/session", &viewer)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&app, "GET", "/app-api/auth/session", &staff)
            .await
            .0,
        StatusCode::OK
    );
}
