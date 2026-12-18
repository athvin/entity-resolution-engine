//! Browser session compatibility, expiry and revocation over real PostgreSQL.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

use crate::common;

async fn session(router: &Router, method: &str, token: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri("/internal/web/session")
        .header("authorization", format!("Session {token}"))
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 8192).await.unwrap();
    let value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (status, value)
}

async fn operator_mints_only_short_lived_viewer_sessions_for_the_deploy_canary() {
    let Some(db) = common::fresh_db("deploy_probe_session").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    let router = app(AppState::with_pg("test-operator".into(), db.dsn().into()));
    let issue = |credential: &str| {
        let request = Request::builder()
            .method("POST")
            .uri("/internal/web/deploy-probe/session")
            .header("authorization", format!("Bearer {credential}"))
            .body(Body::empty())
            .unwrap();
        router.clone().oneshot(request)
    };
    assert_eq!(
        issue("wrong").await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let response = issue("test-operator").await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = to_bytes(response.into_body(), 8192).await.unwrap();
    let issued: Value = serde_json::from_slice(&body).unwrap();
    let token = issued["session_token"].as_str().unwrap();
    let (status, identity) = session(&router, "GET", token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(identity["user"]["isSuperAdmin"], false);
    assert_eq!(
        identity["memberships"],
        json!([{"org":"deploy-canary","role":"viewer"}])
    );
    let row = client
        .query_one(
            "SELECT absolute_expiry,expires_at > clock_timestamp() + interval '11 hours' FROM erweb.sessions WHERE id=$1",
            &[&issued["session_id"].as_str().unwrap()],
        )
        .await
        .unwrap();
    assert!(row.get::<_, bool>(0));
    assert!(row.get::<_, bool>(1));
    assert_eq!(
        session(&router, "DELETE", token).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        session(&router, "GET", token).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn existing_browser_sessions_keep_their_identity_and_expiry_rules() {
    operator_mints_only_short_lived_viewer_sessions_for_the_deploy_canary().await;
    let Some(db) = common::fresh_db("web_session").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    client
        .batch_execute(
            "
        INSERT INTO erweb.users (id,email,display_name,is_super_admin,super_admin_source)
        VALUES ('member','member@example.test','Ada',false,NULL),
               ('staff','staff@example.test','Sam',true,'google_domain');
        INSERT INTO erweb.org_members (user_id,org,role) VALUES
            ('member','zeta','viewer'), ('member','alpha','admin');
    ",
        )
        .await
        .unwrap();
    for (id, user, absolute) in [
        ("ordinary", "member", false),
        ("fixed", "staff", true),
        ("sliding", "staff", false),
    ] {
        let hash = hex::encode(Sha256::digest(id.as_bytes()));
        client.execute("INSERT INTO erweb.sessions (id,user_id,token_hash,last_seen_at,expires_at,absolute_expiry)
                        VALUES ($1,$2,$3,now()-interval '2 hours',now()+interval '12 hours',$4)", &[&id,&user,&hash,&absolute]).await.unwrap();
    }
    let state = AppState::with_pg("test-operator".into(), db.dsn().into());
    let private = app(state.clone());
    let customer = er_server::customer_api::app(state);
    assert_eq!(
        session(&customer, "GET", "ordinary").await.0,
        StatusCode::NOT_FOUND
    );
    let (status, identity) = session(&private, "GET", "ordinary").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        identity,
        json!({
            "sessionId": "ordinary", "user": {"id":"member","email":"member@example.test",
            "displayName":"Ada","isSuperAdmin":false,"superAdminSource":null},
            "memberships":[{"org":"alpha","role":"admin"},{"org":"zeta","role":"viewer"}], "impersonating": null
        })
    );
    check_connection_reuse(&private, &client, &identity).await;
    let times = |row: tokio_postgres::Row| -> (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>) { (row.get(0), row.get(1)) };
    let timestamps = "SELECT last_seen_at, expires_at FROM erweb.sessions WHERE id = $1";
    let renewed = times(client.query_one(timestamps, &[&"ordinary"]).await.unwrap());
    assert!(
        (renewed.1 - renewed.0 - chrono::Duration::hours(720))
            .num_milliseconds()
            .abs()
            < 100
    );
    assert_eq!(session(&private, "GET", "ordinary").await.0, StatusCode::OK);
    assert_eq!(
        times(client.query_one(timestamps, &[&"ordinary"]).await.unwrap()),
        renewed
    );
    let before_staff = times(client.query_one(timestamps, &[&"fixed"]).await.unwrap());
    client
        .batch_execute(
            "UPDATE erweb.sessions SET impersonating_org='alpha',impersonated_role='steward',
        impersonation_expires_at = date_trunc('second',expires_at) WHERE id='fixed'",
        )
        .await
        .unwrap();
    let (status, fixed) = session(&private, "GET", "fixed").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fixed["user"]["isSuperAdmin"], true);
    assert_eq!(fixed["user"]["superAdminSource"], "google_domain");
    let until = before_staff.1.format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
    assert_eq!(
        fixed["impersonating"],
        json!({"org":"alpha","role":"steward","expiresAt":until})
    );
    let after_staff = times(client.query_one(timestamps, &[&"fixed"]).await.unwrap());
    assert!(after_staff.0 > before_staff.0);
    assert_eq!(before_staff.1, after_staff.1);
    let (status, sliding) = session(&private, "GET", "sliding").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sliding["user"]["isSuperAdmin"], false);
    assert_eq!(sliding["user"]["superAdminSource"], Value::Null);
    client
        .batch_execute("UPDATE erweb.sessions SET impersonation_expires_at=now() WHERE id='fixed'")
        .await
        .unwrap();
    assert_eq!(
        session(&private, "GET", "fixed").await.1["impersonating"],
        Value::Null
    );
    client.batch_execute("UPDATE erweb.sessions SET expires_at=now(),last_seen_at=now()-interval '2 hours' WHERE id='sliding';
        UPDATE erweb.users SET disabled_at=now() WHERE id='member'").await.unwrap();
    for id in ["sliding", "ordinary", "unknown"] {
        assert_eq!(
            session(&private, "GET", id).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    for _ in 0..2 {
        assert_eq!(
            session(&private, "DELETE", "fixed").await,
            (StatusCode::NO_CONTENT, Value::Null)
        );
    }
    assert_eq!(
        session(&private, "GET", "fixed").await.0,
        StatusCode::UNAUTHORIZED
    );
    let observer = pg::connect(db.dsn()).await.unwrap();
    read_during_logout(&private, &mut client, &observer).await;
    read_across_expiry(&private, &mut client, &observer).await;
}

// This database belongs to this test. The only other client connection is
// the one that served the cookie lookup.
async fn check_connection_reuse(
    router: &Router,
    client: &tokio_postgres::Client,
    identity: &Value,
) {
    let session_pid = "SELECT pid FROM pg_stat_activity WHERE datname = current_database()
                       AND pid <> pg_backend_pid() AND backend_type = 'client backend'";
    let first: i32 = client.query_one(session_pid, &[]).await.unwrap().get(0);
    assert_eq!(session(router, "GET", "ordinary").await.1, *identity);
    let next: i32 = client.query_one(session_pid, &[]).await.unwrap().get(0);
    assert_eq!(next, first, "subsequent reads reuse the same connection");

    let closed: bool = client
        .query_one("SELECT pg_terminate_backend($1, 5000)", &[&first])
        .await
        .unwrap()
        .get(0);
    assert!(closed);
    assert_eq!(session(router, "GET", "ordinary").await.1, *identity);
    let replacement: i32 = client.query_one(session_pid, &[]).await.unwrap().get(0);
    assert_ne!(replacement, first, "a dropped database connection recovers");
}

async fn read_during_logout(
    router: &Router,
    client: &mut tokio_postgres::Client,
    observer: &tokio_postgres::Client,
) {
    let hash = hex::encode(Sha256::digest(b"revoking"));
    client
        .execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,last_seen_at,expires_at)
                    VALUES ('revoking','staff',$1,now()-interval '2 hours',now()+interval '1 day')",
            &[&hash],
        )
        .await
        .unwrap();

    let tx = client.transaction().await.unwrap();
    er_entities::erweb::sessions::delete::revoke(&tx, &hash)
        .await
        .unwrap();
    let release = async {
        common::wait_for_database_locks(observer, 1).await;
        tx.commit().await.unwrap();
    };
    let (read, ()) = tokio::join!(session(router, "GET", "revoking"), release);
    assert_eq!(read.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        session(router, "GET", "revoking").await.0,
        StatusCode::UNAUTHORIZED
    );
}

async fn read_across_expiry(
    router: &Router,
    client: &mut tokio_postgres::Client,
    observer: &tokio_postgres::Client,
) {
    let fresh = hex::encode(Sha256::digest(b"fresh"));
    let due = hex::encode(Sha256::digest(b"due"));
    client
        .execute(
            "
        INSERT INTO erweb.sessions (id,user_id,token_hash,last_seen_at,expires_at) VALUES
        ('fresh','staff',$1,now(),now()+interval '4 seconds'),
        ('due','staff',$2,now()-interval '2 hours',now()+interval '4 seconds')",
            &[&fresh, &due],
        )
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
    tx.query(
        "SELECT id FROM erweb.sessions WHERE id IN ('fresh','due') FOR UPDATE",
        &[],
    )
    .await
    .unwrap();
    let release = async {
        common::wait_for_database_locks(observer, 2).await;
        observer.query_one("SELECT pg_sleep(GREATEST(0, extract(epoch FROM max(expires_at) - clock_timestamp()))::double precision + 0.02) FROM erweb.sessions WHERE id IN ('fresh','due')", &[]).await.unwrap();
        tx.commit().await.unwrap();
    };
    let (fresh, due, ()) = tokio::join!(
        session(router, "GET", "fresh"),
        session(router, "GET", "due"),
        release
    );
    assert_eq!(fresh.0, StatusCode::UNAUTHORIZED);
    assert_eq!(due.0, StatusCode::UNAUTHORIZED);
    let renewed: i64 = observer
        .query_one(
            "SELECT count(*) FROM erweb.sessions WHERE id IN ('fresh','due') AND expires_at > clock_timestamp()",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(renewed, 0);
}
