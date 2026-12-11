//! The public invitation adapters use these account-service transactions.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;
use crate::pg_browser_datasets::{browser, call};

const ACCEPT: &str = "/internal/web/invitations/accept";
const PREVIEW: &str = "/internal/web/invitations/preview";

async fn post(
    router: &Router,
    path: &str,
    session: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut req = Request::post(path).header("content-type", "application/json");
    if let Some(token) = session {
        req = req.header("authorization", format!("Session {token}"));
    }
    let response = router
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8192).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn invite(db: &tokio_postgres::Client, token: &str, org: &str, role: &str) {
    db.execute("INSERT INTO erweb.invites(id,org,email,role,token_hash,invited_by,expires_at)
        VALUES ($1,$2,'invitee@example.test',$3::text::erweb.org_role,$4,'admin@example.test',now()+interval '1 day')",
        &[&token,&org,&role,&pg::hash_secret(token)]).await.unwrap();
}

#[tokio::test]
async fn invitation_accepts_once_and_keeps_the_members_authenticated_session() {
    let Some(db) = common::fresh_db("web_invitations").await else {
        return;
    };
    let connection = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&connection).await;
    let state = AppState::with_pg("operator-test".into(), db.dsn().into());
    let router = app(state.clone());
    invite(&connection, "first-offer", "first", "viewer").await;
    let token = json!({"token":"first-offer"});
    let (status, offer) = post(&router, PREVIEW, None, token.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        offer,
        json!({"org":"first","email":"invitee@example.test","role":"viewer","needs_account":true})
    );
    let input = json!({"token":"first-offer","input":{"password":"invited-test-password","display_name":"Invited Account"}});
    let (a, b) = tokio::join!(
        post(&router, ACCEPT, None, input.clone()),
        post(&router, ACCEPT, None, input)
    );
    let ((accepted, body), (spent, _)) = if a.0 == StatusCode::CREATED {
        (a, b)
    } else {
        (b, a)
    };
    assert_eq!(accepted, StatusCode::CREATED);
    assert_eq!(spent, StatusCode::NOT_FOUND);
    let session = body["session_token"].as_str().unwrap();
    let user = body["user_id"].as_str().unwrap();
    assert_eq!(body["created_account"], true);
    assert_eq!(
        post(&router, PREVIEW, None, token).await.0,
        StatusCode::NOT_FOUND
    );
    let row=connection.query_one("SELECT m.role::text,o.tour_version,a.session_id=s.id AND a.user_id=m.user_id AS same_actor
        FROM erweb.org_members m JOIN erweb.user_onboarding o USING(user_id,org) JOIN erweb.audit a ON a.user_id=m.user_id
        JOIN erweb.sessions s ON s.token_hash=$1 WHERE m.user_id=$2 AND a.action='auth.invite.accept'",
        &[&pg::hash_secret(session),&user]).await.unwrap();
    assert_eq!(row.get::<_, String>(0), "viewer");
    assert_eq!(row.get::<_, i32>(1), 1);
    assert!(row.get::<_, bool>(2));

    // A signed-in person can accept a second invitation without replacing the session.
    invite(&connection, "second-offer", "second", "steward").await;
    let input = json!({"token":"second-offer","input":{}});
    assert_eq!(
        post(&router, ACCEPT, None, input.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, body) = post(&router, ACCEPT, Some(session), input).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        body,
        json!({"user_id":user,"org":"second","created_account":false,"session_token":null})
    );
    let n: i64 = connection
        .query_one(
            "SELECT count(*) FROM erweb.sessions WHERE user_id=$1",
            &[&user],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, 1);
    signed_browser_invitations(state, &connection, session).await;
}

async fn signed_browser_invitations(
    state: AppState,
    database: &tokio_postgres::Client,
    existing_session: &str,
) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("index.html"),
        "<main>Workspace</main>",
    )
    .unwrap();
    std::fs::write(
        directory.path().join("invite.html"),
        "<main>Invitation</main>",
    )
    .unwrap();
    let web = browser(state, directory.path(), false);
    let origin = Some("https://example.test");

    invite(database, "browser-active", "first", "viewer").await;
    let page = web
        .clone()
        .oneshot(
            Request::get("/invite/browser-active")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(page.headers()[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(page.headers()[header::CACHE_CONTROL], "no-store");

    let path = "/api/invites/browser-active";
    let (status, preview) = call(&web, Method::GET, path, None, None, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["needs_account"], false);
    assert_eq!(
        call(
            &web,
            Method::POST,
            path,
            Some(existing_session),
            None,
            json!({})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&web, Method::POST, path, None, origin, json!({}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, accepted) = call(
        &web,
        Method::POST,
        path,
        Some(existing_session),
        origin,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{accepted}");
    assert_eq!(accepted["created_account"], false);
    assert!(accepted.get("session_token").is_none());

    database
        .execute(
            "INSERT INTO erweb.invites(id,org,email,role,token_hash,invited_by,expires_at)
         VALUES ('browser-new','first','new-invitee@example.test','viewer',$1,
                 'admin@example.test',now()+interval '1 day')",
            &[&pg::hash_secret("browser-new")],
        )
        .await
        .unwrap();
    let accept = web
        .clone()
        .oneshot(
            Request::post("/api/invites/browser-new")
                .header(header::ORIGIN, "https://example.test")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"display_name":"New invitee","password":"fresh-invite-test-password"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(accept.status(), StatusCode::CREATED);
    let cookie = accept.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        cookie.starts_with("er_session=")
            && cookie.contains("; HttpOnly")
            && cookie.ends_with("; Secure")
    );
    let raw = to_bytes(accept.into_body(), 8192).await.unwrap();
    let body: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(body["created_account"], true);
    assert!(body.get("session_token").is_none());

    let token = cookie
        .split_once(';')
        .unwrap()
        .0
        .strip_prefix("er_session=")
        .unwrap();
    let (status, context) = call(
        &web,
        Method::GET,
        "/app-api/auth/session",
        Some(token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(context["user"]["id"], body["user_id"]);
}
