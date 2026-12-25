//! Staff view changes and audit records share the browser-session transaction.
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    common,
    pg_browser_datasets::{browser, call},
};

async fn request(
    router: &Router,
    method: &str,
    token: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let path = if method == "GET" {
        "/internal/web/session"
    } else {
        "/internal/web/impersonation"
    };
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Session {token}"))
        .header("content-type", "application/json")
        .header(
            "traceparent",
            "00-01020304050607080910111213141516-0102030405060708-01",
        )
        .body(payload.map_or_else(Body::empty, |v| Body::from(v.to_string())))
        .unwrap();
    let res = router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let body = to_bytes(res.into_body(), 8192).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn staff_views_preserve_session_scope_and_audit_atomically() {
    let Some(db) = common::fresh_db("staff_view").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute("
        INSERT INTO public.orgs(id,name,config_path) VALUES ('one','red','/red'),('two','blue','/blue');
        INSERT INTO erweb.users(id,email,display_name,is_super_admin,super_admin_source)
            VALUES ('root','root@example.test','Staff',true,'google_domain'),
                   ('member','member@example.test','Member',false,NULL);
    ").await.unwrap();
    for (token, user, absolute) in [
        ("fixed", "root", true),
        ("sliding", "root", false),
        ("member", "member", false),
    ] {
        let hash = pg::hash_secret(token);
        client
            .execute(
                "INSERT INTO erweb.sessions(id,user_id,token_hash,expires_at,absolute_expiry)
                         VALUES ($1,$2,$3,now()+interval '12 hours',$4)",
                &[&token, &user, &hash, &absolute],
            )
            .await
            .unwrap();
    }
    let state = AppState::with_pg("test-operator".into(), db.dsn().into());
    let private = app(state.clone());
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let browser = browser(state.clone(), root.path(), false);
    let customer = er_server::customer_api::app(state);
    let red = || Some(json!({"org":"red","role":"viewer"}));
    let blue = || Some(json!({"org":"blue","role":"steward"}));
    assert_eq!(
        request(&customer, "POST", "fixed", red()).await.0,
        StatusCode::NOT_FOUND
    );
    for (token, expected) in [
        ("unknown", StatusCode::UNAUTHORIZED),
        ("member", StatusCode::NOT_FOUND),
        ("sliding", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(request(&private, "POST", token, red()).await.0, expected);
    }
    for (payload, status) in [
        (
            json!({"org":"red","role":"operator"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"org":"missing","role":"viewer"}),
            StatusCode::NOT_FOUND,
        ),
    ] {
        assert_eq!(
            request(&private, "POST", "fixed", Some(payload)).await.0,
            status
        );
    }
    let (status, view) = request(&private, "POST", "fixed", red()).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let ttl = view["expires_at"]
        .as_str()
        .unwrap()
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap()
        - chrono::Utc::now();
    assert!((3590..=3601).contains(&ttl.num_seconds()));
    assert_eq!(
        request(&private, "GET", "fixed", None).await.1["impersonating"],
        json!({"org":"red","role":"viewer","expiresAt":view["expires_at"]})
    );

    client
        .batch_execute(
            "ALTER TABLE erweb.audit ADD CONSTRAINT fail_blue_audit CHECK (acting_org <> 'blue')",
        )
        .await
        .unwrap();
    assert_eq!(
        request(&private, "POST", "fixed", blue()).await.0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        request(&private, "GET", "fixed", None).await.1["impersonating"]["org"],
        "red"
    );
    client
        .batch_execute("ALTER TABLE erweb.audit DROP CONSTRAINT fail_blue_audit")
        .await
        .unwrap();
    assert_eq!(
        request(&private, "POST", "fixed", blue()).await.0,
        StatusCode::OK
    );

    client
        .batch_execute("UPDATE erweb.users SET is_super_admin=false WHERE id='root'")
        .await
        .unwrap();
    assert_eq!(
        request(&private, "POST", "fixed", red()).await.0,
        StatusCode::NOT_FOUND
    );
    let (first, second) = tokio::join!(
        request(&private, "DELETE", "fixed", None),
        request(&private, "DELETE", "fixed", None)
    );
    for response in [first, second] {
        assert_eq!(response, (StatusCode::OK, json!({"ok":true})));
    }
    assert_eq!(
        request(&private, "GET", "fixed", None).await.1["impersonating"],
        Value::Null
    );

    let rows = client
        .query(
            "SELECT action,acting_org,acting_role,impersonating,detail,user_id,session_id,trace_id
        FROM erweb.audit ORDER BY acting_org,action",
            &[],
        )
        .await
        .unwrap();
    let expected = [
        ("impersonation.start", "blue", "viewer", true, "steward"),
        ("impersonation.stop", "blue", "steward", true, "steward"),
        ("impersonation.start", "red", "super_admin", false, "viewer"),
    ];
    assert_eq!(rows.len(), expected.len());
    for (row, (action, org, actor_role, acting, role)) in rows.iter().zip(expected) {
        assert_eq!(row.get::<_, String>(0), action);
        assert_eq!(row.get::<_, String>(1), org);
        assert_eq!(row.get::<_, String>(2), actor_role);
        assert_eq!(row.get::<_, bool>(3), acting);
        assert_eq!(row.get::<_, Value>(4), json!({"role":role}));
        assert_eq!(row.get::<_, String>(5), "root");
        assert_eq!(row.get::<_, String>(6), "fixed");
        assert_eq!(row.get::<_, String>(7), "01020304050607080910111213141516");
    }
    client
        .batch_execute("UPDATE erweb.users SET is_super_admin=true WHERE id='root'")
        .await
        .unwrap();
    const ORIGIN: &str = "https://example.test";
    const BROWSER: &str = "/api/impersonation";
    assert_eq!(
        call(
            &browser,
            Method::POST,
            BROWSER,
            Some("fixed"),
            None,
            red().unwrap()
        )
        .await
        .0,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(
        call(
            &browser,
            Method::POST,
            BROWSER,
            Some("member"),
            Some(ORIGIN),
            red().unwrap()
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
    );
    let (status, native) = call(
        &browser,
        Method::POST,
        BROWSER,
        Some("fixed"),
        Some(ORIGIN),
        red().unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        request(&private, "GET", "fixed", None).await.1["impersonating"],
        json!({"org":"red","role":"viewer","expiresAt":native["expires_at"]}),
    );
    assert_eq!(
        call(
            &browser,
            Method::DELETE,
            BROWSER,
            Some("fixed"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(
        call(
            &browser,
            Method::DELETE,
            BROWSER,
            Some("fixed"),
            Some(ORIGIN),
            Value::Null
        )
        .await,
        (StatusCode::OK, json!({"ok":true})),
    );
    assert_eq!(
        request(&private, "GET", "fixed", None).await.1["impersonating"],
        Value::Null
    );
}
