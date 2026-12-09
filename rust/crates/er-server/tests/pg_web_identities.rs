//! Profile sign-in methods use the same per-account lock as the previous release.
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

async fn methods(router: &Router, token: &str, id: Option<&str>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(if id.is_some() { "DELETE" } else { "GET" })
        .uri("/internal/web/identities")
        .header("authorization", format!("Session {token}"))
        .header("content-type", "application/json")
        .header(
            "traceparent",
            "00-01020304050607080910111213141516-0102030405060708-01",
        )
        .body(id.map_or_else(Body::empty, |id| Body::from(json!({"id":id}).to_string())))
        .unwrap();
    let response = router.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 8192).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn profile_keeps_one_signin_method_and_audits_committed_removals() {
    let Some(db) = common::fresh_db("web_identities").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    client
        .batch_execute(
            "
        INSERT INTO erweb.users(id,email,display_name,password_hash)
            VALUES ('member','member@example.test','Member',NULL),
                   ('other','other@example.test','Other','fixture-password-hash');
        INSERT INTO erweb.identities(id,user_id,provider,subject,email_at_link,created_at)
            VALUES ('a','member','google','s1','one@example.test','2025-01-01T00:00:00Z'),
                   ('b','member','google','s2','two@example.test','2025-01-02T00:00:00Z'),
                   ('c','other','google','s3','three@example.test','2025-01-03T00:00:00Z');
    ",
        )
        .await
        .unwrap();
    for (session, user) in [
        ("session-one", "member"),
        ("session-two", "member"),
        ("session-three", "other"),
    ] {
        client.execute("INSERT INTO erweb.sessions(id,user_id,token_hash,expires_at) VALUES ($1,$2,$3,now()+interval '1 hour')",
            &[&session,&user,&pg::hash_secret(session)]).await.unwrap();
    }
    let router = app(AppState::with_pg("fixture".into(), db.dsn().into()));
    assert_eq!(
        methods(&router, "signed-out", None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, account) = methods(&router, "session-one", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(account["has_password"], false);
    assert_eq!(account["identities"].as_array().unwrap().len(), 2);
    assert_eq!(
        account["identities"][0],
        json!({"id":"a","provider":"google","email_at_link":"one@example.test","created_at":"2025-01-01T00:00:00.000Z","last_login_at":null})
    );
    assert_eq!(
        methods(&router, "session-one", Some("c")).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        methods(&router, "session-one", Some("")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        methods(&router, "session-one", Some(&"🙂".repeat(33)))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (first, second) = tokio::join!(
        methods(&router, "session-one", Some("a")),
        methods(&router, "session-two", Some("b"))
    );
    let (removed, kept) = match (first.0, second.0) {
        (StatusCode::OK, StatusCode::CONFLICT) => ("session-one", "b"),
        (StatusCode::CONFLICT, StatusCode::OK) => ("session-two", "a"),
        other => panic!("unexpected pair {other:?}"),
    };
    let remaining = methods(&router, "session-one", None).await.1;
    assert_eq!(remaining["identities"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["identities"][0]["id"], kept);
    let audit = client.query_one("SELECT user_id,acting_org,acting_role,impersonating,detail,session_id,trace_id FROM erweb.audit WHERE action='auth.identity.unlink'",&[]).await.unwrap();
    assert_eq!(audit.get::<_, String>("user_id"), "member");
    assert_eq!(audit.get::<_, Option<String>>("acting_org"), None);
    assert_eq!(audit.get::<_, String>("acting_role"), "user");
    assert!(!audit.get::<_, bool>("impersonating"));
    assert_eq!(
        audit.get::<_, Value>("detail"),
        json!({"provider":"google"})
    );
    assert_eq!(audit.get::<_, String>("session_id"), removed);
    assert_eq!(
        audit.get::<_, String>("trace_id"),
        "01020304050607080910111213141516"
    );

    assert_eq!(
        methods(&router, "session-three", None).await.1["has_password"],
        true
    );
    client.batch_execute("ALTER TABLE erweb.audit ADD CONSTRAINT fixture_audit_failure CHECK (user_id <> 'other')").await.unwrap();
    assert_eq!(
        methods(&router, "session-three", Some("c")).await.0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        methods(&router, "session-three", None).await.1["identities"][0]["id"],
        "c"
    );
    client
        .batch_execute("ALTER TABLE erweb.audit DROP CONSTRAINT fixture_audit_failure")
        .await
        .unwrap();
    assert_eq!(
        methods(&router, "session-three", Some("c")).await,
        (StatusCode::OK, json!({"unlinked":true}))
    );
    assert_eq!(
        methods(&router, "session-three", None).await.1,
        json!({"identities":[],"has_password":true,"google_available":false})
    );
}
