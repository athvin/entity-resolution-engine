//! Exercise the private web mutation through HTTP and the web schema's real migrations.

use std::path::Path;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

use crate::common;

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
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../frontend/drizzle");
    let mut migrations: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "sql"))
        .collect();
    migrations.sort();
    for path in migrations {
        client
            .batch_execute(&std::fs::read_to_string(path).unwrap())
            .await
            .unwrap();
    }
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
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let waiting: i64 = observer
                    .query_one("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock'", &[])
                    .await.unwrap().get(0);
                if waiting >= 2 { break; }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await.expect("both membership requests reached the database lock");
        tx.commit().await.unwrap();
    };
    let (demote, remove, ()) = tokio::join!(
        change(router, "root", "red", "alice", Some("viewer")),
        change(router, "root", "red", "bob", None),
        release
    );
    (demote, remove)
}
