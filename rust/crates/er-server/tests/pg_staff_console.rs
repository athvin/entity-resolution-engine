//! Exercise the staff browser boundary with a real web store and control plane.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use er_server::provision::{Mode, Profile};
use er_server::{AppState, browser_api, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const ORIGIN: &str = "https://example.test";

async fn call(
    router: &Router,
    method: Method,
    path: &str,
    session: Option<&str>,
    origin: Option<&str>,
    input: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(session) = session {
        request = request.header(header::COOKIE, format!("er_session={session}"));
    }
    if let Some(origin) = origin {
        request = request.header(header::ORIGIN, origin);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::from(input.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn staff_reads_and_writes_are_scoped_audited_and_replayable() {
    let Some(db) = common::fresh_db("staff_console").await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let config = dir.path().join("starter.yaml");
    std::fs::write(
        &config,
        include_str!("../../er-cli/tests/fixtures/test.yaml"),
    )
    .unwrap();
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.orgs (id,name,config_path) VALUES
               ('alpha-id','alpha','/fixture/alpha.yaml'),('beta-id','beta','/fixture/beta.yaml');
             INSERT INTO public.jobs (id,org_id,kind) VALUES ('fixture-job','alpha-id','provision');
             INSERT INTO public.audit_log (actor,org,action)
               VALUES ('fixture','alpha','fixture.control');
             INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES
               ('staff','staff@example.test','Staff',TRUE),('tenant','tenant@example.test','Tenant',FALSE);
             INSERT INTO erweb.org_members (user_id,org,role) VALUES ('tenant','alpha','admin');
             INSERT INTO erweb.orgs_registry (org,display_name,provisioned_by_user)
               VALUES ('alpha','Workspace Alpha','staff');
             INSERT INTO erweb.org_credentials (org,role,key_id,ciphertext,nonce)
               VALUES ('alpha','viewer','fixture-credential','fixture','fixture');
             INSERT INTO erweb.audit (id,user_id,acting_org,acting_role,action)
               VALUES ('fixture-audit','staff','beta','super_admin','fixture.browser');",
        )
        .await
        .unwrap();
    assert!(
        pg::create_dataset_byo(
            &client,
            "alpha-id",
            "default",
            None,
            "person",
            "/fixture/alpha.yaml",
            &json!({}),
            None,
            None,
            None,
        )
        .await
        .unwrap()
    );
    for (id, user, future) in [
        ("staff-session", "staff", 1_i32),
        ("tenant-session", "tenant", 1),
        ("impersonating-session", "staff", 1),
        ("expired-session", "staff", -1),
    ] {
        client
            .execute(
                "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at)
             VALUES ($1,$2,$3,now()+CAST($4 AS integer)*interval '1 hour')",
                &[&id, &user, &pg::hash_secret(id), &future],
            )
            .await
            .unwrap();
    }
    client
        .execute(
            "UPDATE erweb.sessions SET impersonating_org='alpha',impersonated_role='viewer',
           impersonation_expires_at=now()+interval '1 hour' WHERE id='impersonating-session'",
            &[],
        )
        .await
        .unwrap();
    let state = AppState::with_pg("fixture-operator".into(), db.dsn().into())
        .with_web_vault("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
        .unwrap()
        .with_provision(Ok(Some(Profile {
            mode: Mode::Local,
            root: dir.path().join("workspaces"),
            config_template: config,
            account_config_template: None,
            maint_dsn: None,
            data_template: None,
            env_extra: serde_json::Map::new(),
            account_env_extra: serde_json::Map::new(),
            engine_seed_dir: None,
        })));
    let router = browser_api::app(
        state,
        dir.path(),
        browser_api::BrowserConfig {
            origin: ORIGIN.into(),
            asset_dir: None,
            insecure_cookies: false,
            tours: false,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap();
    let staff = Some("staff-session");
    let impersonating = Some("impersonating-session");
    let tenant = Some("tenant-session");
    for path in [
        "/api/admin/orgs",
        "/api/admin/orgs/alpha",
        "/api/admin/jobs",
        "/api/admin/audit",
    ] {
        for (session, status) in [
            (staff, StatusCode::OK),
            (impersonating, StatusCode::OK),
            (tenant, StatusCode::NOT_FOUND),
            (Some("expired-session"), StatusCode::UNAUTHORIZED),
            (None, StatusCode::UNAUTHORIZED),
        ] {
            assert_eq!(
                call(&router, Method::GET, path, session, None, Value::Null)
                    .await
                    .0,
                status
            );
        }
    }
    let orgs = call(
        &router,
        Method::GET,
        "/api/admin/orgs",
        staff,
        None,
        Value::Null,
    )
    .await
    .1;
    assert_eq!(orgs[0]["display_name"], "Workspace Alpha");
    assert_eq!(orgs[0]["has_credentials"], true);
    let detail = call(
        &router,
        Method::GET,
        "/api/admin/orgs/alpha",
        staff,
        None,
        Value::Null,
    )
    .await
    .1;
    assert_eq!(detail["has_credentials"], false);
    let jobs = call(
        &router,
        Method::GET,
        "/api/admin/jobs?org=alpha&limit=1",
        staff,
        None,
        Value::Null,
    )
    .await
    .1;
    assert_eq!(jobs[0]["org"], "alpha");
    assert_eq!(
        call(
            &router,
            Method::GET,
            "/api/admin/jobs?org=missing",
            staff,
            None,
            Value::Null
        )
        .await,
        (StatusCode::OK, json!([])),
    );
    let audit = call(
        &router,
        Method::GET,
        "/api/admin/audit?org=alpha",
        staff,
        None,
        Value::Null,
    )
    .await
    .1;
    assert_eq!(audit["control_plane"][0]["action"], "fixture.control");
    assert_eq!(audit["app"][0]["actingOrg"], "beta");

    let origin = Some(ORIGIN);
    let patch = "/api/admin/orgs/alpha/resources";
    assert_eq!(
        call(
            &router,
            Method::PATCH,
            patch,
            staff,
            None,
            json!({"duckdb_threads":2})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &router,
            Method::PATCH,
            patch,
            tenant,
            origin,
            json!({"duckdb_threads":2})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &router,
            Method::PATCH,
            patch,
            staff,
            origin,
            json!({"duckdb_threads":99})
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        call(
            &router,
            Method::PATCH,
            patch,
            impersonating,
            origin,
            json!({"duckdb_threads":2,"duckdb_memory_limit":"2GB"})
        )
        .await,
        (
            StatusCode::OK,
            json!({"duckdb_threads":2,"duckdb_memory_limit":"2GB"})
        )
    );
    client.batch_execute("ALTER TABLE erweb.audit ADD CONSTRAINT fixture_check CHECK (action <> 'org.resources') NOT VALID")
        .await.unwrap();
    assert_eq!(
        call(
            &router,
            Method::PATCH,
            patch,
            staff,
            origin,
            json!({"duckdb_threads":3})
        )
        .await
        .0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let persisted = pg::get_dataset(&client, "alpha-id", "default")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.env["ER_DUCKDB_THREADS"], "2");
    let audit = call(
        &router,
        Method::GET,
        "/api/admin/audit",
        staff,
        None,
        Value::Null,
    )
    .await
    .1;
    assert!(
        audit["app"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["action"] == "org.resources"
                && entry["userId"] == "staff"
                && entry["actingRole"] == "viewer"
                && entry["sessionId"] == "impersonating-session")
    );

    let lifecycle = "/api/admin/orgs/alpha/lifecycle";
    for (action, state) in [("suspend", "suspended"), ("resume", "active")] {
        assert_eq!(
            call(
                &router,
                Method::POST,
                lifecycle,
                staff,
                origin,
                json!({"action":action})
            )
            .await,
            (StatusCode::OK, json!({"name":"alpha","state":state}))
        );
    }
    let register = "/api/admin/orgs/beta/register";
    for _ in 0..2 {
        assert_eq!(
            call(&router, Method::POST, register, staff, origin, json!({})).await,
            (StatusCode::OK, json!({"registered":true}))
        );
    }
    let key_count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM public.api_keys WHERE org_id='beta-id'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(key_count, 3);
    let route = "/api/admin/orgs";
    let create = json!({"name":"replay-org","display_name":"Replay fixture"});
    let (first, replay) = tokio::join!(
        call(&router, Method::POST, route, staff, origin, create.clone()),
        call(
            &router,
            Method::POST,
            route,
            impersonating,
            origin,
            create.clone()
        ),
    );
    assert_eq!(first.0, StatusCode::CREATED, "{:?}", first.1);
    assert_eq!(replay.0, StatusCode::CREATED, "{:?}", replay.1);
    assert_eq!(first.1["job_id"], replay.1["job_id"]);
    assert_eq!(first.1["state"], "provisioning");
    assert!(first.1["tenant"].is_null());
    assert_ne!(
        first.1.get("admin_key").is_some(),
        replay.1.get("admin_key").is_some()
    );
    pg::mark(&client, first.1["job_id"].as_str().unwrap(), "failed")
        .await
        .unwrap();
    let retry = call(&router, Method::POST, route, staff, origin, create).await;
    assert_eq!(retry.0, StatusCode::CREATED);
    assert_ne!(retry.1["job_id"], first.1["job_id"]);
    assert!(retry.1.get("admin_key").is_none());
}
