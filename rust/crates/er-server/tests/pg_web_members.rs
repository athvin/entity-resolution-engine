//! Exercise browser sessions and membership through HTTP over the migrated web schema.

use std::time::Duration;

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

#[tokio::test]
async fn existing_browser_sessions_keep_their_identity_and_expiry_rules() {
    let Some(db) = common::fresh_db("web_session").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();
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
}

#[tokio::test]
async fn session_read_waiting_for_a_logout_observes_the_revocation() {
    let Some(db) = common::fresh_db("web_logout").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute("INSERT INTO erweb.users (id,email,display_name) VALUES ('member','member@example.test','Ada')").await.unwrap();
    let hash = hex::encode(Sha256::digest(b"ordinary"));
    client
        .execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,last_seen_at,expires_at)
                    VALUES ('old','member',$1,now()-interval '2 hours',now()+interval '1 day')",
            &[&hash],
        )
        .await
        .unwrap();

    let router = app(AppState::with_pg("test-operator".into(), db.dsn().into()));
    let tx = client.transaction().await.unwrap();
    er_entities::erweb::sessions::delete::revoke(&tx, &hash)
        .await
        .unwrap();
    let release = async {
        let observer = pg::connect(db.dsn()).await.unwrap();
        wait_for_database_locks(&observer, 1).await;
        tx.commit().await.unwrap();
    };
    let (read, ()) = tokio::join!(session(&router, "GET", "ordinary"), release);
    assert_eq!(read.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        session(&router, "GET", "ordinary").await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn expiry_is_checked_after_waiting_for_the_session_row() {
    let Some(db) = common::fresh_db("web_deadline").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    let router = app(AppState::with_pg("test-operator".into(), db.dsn().into()));
    let observer = pg::connect(db.dsn()).await.unwrap();
    client.batch_execute("INSERT INTO erweb.users (id,email,display_name) VALUES ('member','member@example.test','Ada')").await.unwrap();
    let fresh = hex::encode(Sha256::digest(b"fresh"));
    let due = hex::encode(Sha256::digest(b"due"));
    client
        .execute(
            "
        INSERT INTO erweb.sessions (id,user_id,token_hash,last_seen_at,expires_at) VALUES
        ('fresh','member',$1,now(),now()+interval '4 seconds'),
        ('due','member',$2,now()-interval '2 hours',now()+interval '4 seconds')",
            &[&fresh, &due],
        )
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
    tx.query("SELECT id FROM erweb.sessions FOR UPDATE", &[])
        .await
        .unwrap();
    let release = async {
        wait_for_database_locks(&observer, 2).await;
        observer.query_one("SELECT pg_sleep(GREATEST(0, extract(epoch FROM max(expires_at) - clock_timestamp()))::double precision + 0.02) FROM erweb.sessions", &[]).await.unwrap();
        tx.commit().await.unwrap();
    };
    let (fresh, due, ()) = tokio::join!(
        session(&router, "GET", "fresh"),
        session(&router, "GET", "due"),
        release
    );
    assert_eq!(fresh.0, StatusCode::UNAUTHORIZED);
    assert_eq!(due.0, StatusCode::UNAUTHORIZED);
    let renewed: i64 = observer
        .query_one(
            "SELECT count(*) FROM erweb.sessions WHERE expires_at > clock_timestamp()",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(renewed, 0);
}

async fn wait_for_database_locks(observer: &tokio_postgres::Client, required: i64) {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let waiting: i64 = observer
                .query_one("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock'", &[])
                .await.unwrap().get(0);
            if waiting >= required {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }).await.expect("HTTP requests reached the database lock");
}

async fn change(
    router: &Router,
    token: &str,
    org: &str,
    target: &str,
    role: Option<&str>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(if role.is_some() { "PATCH" } else { "DELETE" })
        .uri(format!("/api/orgs/{org}/members/{target}"))
        .header("authorization", format!("Session {token}"))
        .header("content-type", "application/json")
        .header(
            "traceparent",
            "00-01020304050607080910111213141516-0102030405060708-01",
        )
        .body(role.map_or_else(Body::empty, |role| {
            Body::from(json!({"role":role}).to_string())
        }))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 8192).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn membership_mutations_preserve_an_admin_and_audit_the_real_session() {
    let Some(db) = common::fresh_db("web_members").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    for user in ["root", "alice", "bob", "viewer", "outsider"] {
        client.execute("INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES ($1,$1,$1,$2)", &[&user, &(user == "root")]).await.unwrap();
        let hash = hex::encode(Sha256::digest(user.as_bytes()));
        client.execute("INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')", &[&user,&hash]).await.unwrap();
    }
    client.batch_execute("INSERT INTO erweb.org_members (user_id,org,role) VALUES ('alice','red','admin'),('bob','red','admin'),('viewer','red','viewer'),('alice','blue','admin')").await.unwrap();
    let router = app(AppState::with_pg("test-operator".into(), db.dsn().into()));
    assert_eq!(
        change(&router, "invalid", "red", "bob", None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        change(&router, "outsider", "red", "bob", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        change(&router, "viewer", "red", "bob", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        change(&router, "alice", "red", "alice", None).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        change(&router, "alice", "red", "alice", Some("viewer"))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        change(&router, "alice", "red", "missing", Some("admin"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        change(&router, "alice", "red", "bob", Some("operator"))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (demote, remove) = competing_changes(&router, db.dsn()).await;
    let mut statuses = [demote.0, remove.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let admins: i64 = client
        .query_one(
            "SELECT count(*) FROM erweb.org_members WHERE org='red' AND role='admin'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(admins, 1);
    let events = client
        .query(
            "SELECT user_id, session_id, acting_role, trace_id FROM erweb.audit",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    for (index, value) in [
        "root",
        "root",
        "super_admin",
        "01020304050607080910111213141516",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(events[0].get::<_, String>(index), *value);
    }
    assert_eq!(
        change(&router, "root", "blue", "alice", None).await.0,
        StatusCode::CONFLICT
    );
    client.batch_execute("UPDATE erweb.sessions SET impersonating_org='red',impersonated_role='viewer',impersonation_expires_at=now()+interval '1 hour' WHERE id='root'").await.unwrap();
    assert_eq!(
        change(&router, "root", "red", "viewer", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        change(&router, "root", "blue", "alice", None).await.0,
        StatusCode::NOT_FOUND
    );
    client
        .batch_execute("UPDATE erweb.sessions SET impersonated_role='admin' WHERE id='root'")
        .await
        .unwrap();
    assert_eq!(
        change(&router, "root", "red", "viewer", Some("steward"))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        change(&router, "root", "red", "viewer", None).await.0,
        StatusCode::OK
    );
    let impersonated: i64 = client.query_one("SELECT count(*) FROM erweb.audit WHERE impersonating AND acting_role='admin' AND user_id='root'", &[]).await.unwrap().get(0);
    assert_eq!(impersonated, 2);
    // A stale impersonation row cannot confer staff access after revocation.
    client
        .batch_execute("UPDATE erweb.users SET is_super_admin=false WHERE id='root'")
        .await
        .unwrap();
    assert_eq!(
        change(&router, "root", "red", "alice", None).await.0,
        StatusCode::NOT_FOUND
    );
    client
        .batch_execute("UPDATE erweb.sessions SET expires_at=now() WHERE id='root'")
        .await
        .unwrap();
    assert_eq!(
        change(&router, "root", "red", "viewer", None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

/// Hold both targets until both requests are waiting on database locks. Without
/// per-workspace serialization, both could read the two admins and then succeed.
async fn competing_changes(
    router: &Router,
    dsn: &str,
) -> ((StatusCode, Value), (StatusCode, Value)) {
    let mut client = pg::connect(dsn).await.unwrap();
    let tx = client.transaction().await.unwrap();
    tx.query(
        "SELECT user_id FROM erweb.org_members WHERE org='red' AND role='admin' FOR UPDATE",
        &[],
    )
    .await
    .unwrap();
    let release = async move {
        let observer = pg::connect(dsn).await.unwrap();
        wait_for_database_locks(&observer, 2).await;
        tx.commit().await.unwrap();
    };
    let (demote, remove, ()) = tokio::join!(
        change(router, "root", "red", "alice", Some("viewer")),
        change(router, "root", "red", "bob", None),
        release
    );
    (demote, remove)
}
