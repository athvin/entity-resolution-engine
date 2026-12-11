//! Founder provisioning phases reflect rows in the web and control stores.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use er_server::{AppState, app, browser_api, pg};
use ring::{aead, hkdf};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

async fn post(
    router: &Router,
    route: &str,
    session: Option<&str>,
    input: Value,
) -> (StatusCode, Value) {
    let mut request = Request::post(format!("/internal/web/signup/{route}"))
        .header("content-type", "application/json");
    if let Some(token) = session {
        request = request.header("authorization", format!("Session {token}"));
    }
    let request = request.body(Body::from(input.to_string())).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8192).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn status(router: &Router, user: &str) -> (StatusCode, Value) {
    post(
        router,
        "status",
        Some(user),
        json!({"org":"founder-workspace"}),
    )
    .await
}

const SITE: &str = "https://example.test";

async fn browser_request(
    router: &Router,
    request: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, 8192).await.unwrap();
    (
        parts.status,
        parts.headers,
        serde_json::from_slice(&body).unwrap(),
    )
}

fn browser_post(path: &str, pending: Option<&Value>, input: Value) -> Request<Body> {
    let mut request = Request::post(path)
        .header(header::ORIGIN, SITE)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(pending) = pending {
        request = request.header(
            header::COOKIE,
            format!("er_pending_identity={}", pending.as_str().unwrap()),
        );
    }
    request.body(Body::from(input.to_string())).unwrap()
}

async fn browser_get(router: &Router, path: &str, cookie: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    let (status, headers, body) = browser_request(router, request).await;
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    (status, body)
}

fn browser_session(headers: &axum::http::HeaderMap) -> &str {
    let mut cookies = headers.get_all(header::SET_COOKIE).iter();
    let session = cookies.next().unwrap().to_str().unwrap();
    let clear_pending = cookies.next().unwrap().to_str().unwrap();
    assert!(cookies.next().is_none());
    assert_eq!(
        clear_pending,
        "er_pending_identity=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure"
    );
    let (session, options) = session.split_once(';').unwrap();
    assert_eq!(
        options,
        " Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000; Secure"
    );
    session
}

const TEST_SECRET: &str = "founder-signup-test-only-cookie-key-base";

/// Simulate a verified sign-in left by the previous release. The provider
/// callbacks have their own coverage, including compatibility with Next.js.
fn founder_request(subject: &str, slug: &str) -> Value {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(TEST_SECRET.as_bytes());
    let material = prk
        .expand(&[b"er-sealed-cookie:pending-identity"], &aead::AES_256_GCM)
        .unwrap();
    let key = aead::LessSafeKey::new(material.into());
    let iv: [u8; 12] = rand::random();
    let mut body = serde_json::to_vec(&json!({
        "exp": chrono::Utc::now().timestamp_millis() + 900_000,
        "payload": {"sub": subject, "email": format!("{subject}@example.test")},
    }))
    .unwrap();
    let tag = key
        .seal_in_place_separate_tag(
            aead::Nonce::assume_unique_for_key(iv),
            aead::Aad::from(b"pending-identity"),
            &mut body,
        )
        .unwrap();
    let pending = [
        URL_SAFE_NO_PAD.encode(iv),
        URL_SAFE_NO_PAD.encode(body),
        URL_SAFE_NO_PAD.encode(tag),
    ]
    .join(".");
    json!({"pending":pending,"input":{
        "display_name":"Founder Workspace","entity_type":"account","terms_accepted":true,"slug":slug
    }})
}

#[tokio::test]
async fn signup_provisions_a_workspace_once_and_recovers_a_failed_attempt() {
    signup_commits_the_workspace_and_job_once_and_recovers_a_failed_attempt().await;
    only_the_founder_reads_the_workspace_phases_as_provisioning_progresses().await;
}

async fn verify_browser_invitation(browser: &Router) {
    let request = founder_request("invitee", "another-workspace");
    let pending = &request["pending"];
    let cookie = format!("er_pending_identity={}", pending.as_str().unwrap());
    assert_eq!(
        browser_get(browser, "/app-api/auth/onboarding/join", "").await,
        (StatusCode::OK, json!({"redirect":"/login?error=sso_state"})),
    );
    assert_eq!(
        browser_get(browser, "/app-api/auth/onboarding/welcome", &cookie).await,
        (StatusCode::OK, json!({"redirect":"/join"})),
    );
    let (status, offers) = browser_get(browser, "/app-api/auth/onboarding/join", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(offers["email"], "invitee@example.test");
    assert_eq!(offers["live"][0]["invite_id"], "offer");
    let confirm = || {
        browser_post(
            "/api/auth/join",
            Some(pending),
            json!({"invite_ids":["offer"]}),
        )
    };
    let (status, headers, receipt) = browser_request(browser, confirm()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt, json!({"ok":true,"redirect":"/other"}));
    let session = browser_session(&headers);
    assert_eq!(
        browser_get(browser, "/app-api/auth/session", session)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        browser_request(browser, confirm()).await.0,
        StatusCode::CONFLICT
    );
}

async fn signup_commits_the_workspace_and_job_once_and_recovers_a_failed_attempt() {
    use er_server::provision::{Mode, Profile};

    let Some(db) = common::fresh_db("web_founder_registration").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    let dir = tempfile::tempdir().unwrap();
    let account = dir.path().join("account.yaml");
    std::fs::write(
        &account,
        include_str!("../../../../fixtures/static/acct_10/config.yaml"),
    )
    .unwrap();
    let state = AppState::with_pg("operator-test".into(), db.dsn().into())
        .with_web_vault("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
        .unwrap()
        .with_web_signin(|name| {
            Some(
                match name {
                    "ERWEB_GOOGLE_SSO_ENABLED"
                    | "ERWEB_SELF_SERVE_SIGNUP_ENABLED"
                    | "ERWEB_SIGNUP_DAILY_CAP" => "1",
                    "ERWEB_SESSION_SECRET" => TEST_SECRET,
                    "ERWEB_PUBLIC_BASE_URL" => "http://localhost:3200",
                    "ERWEB_OIDC_GOOGLE_CLIENT_ID" => "test-provider-client",
                    "ERWEB_OIDC_GOOGLE_CLIENT_SECRET" => "test-provider-secret",
                    _ => return None,
                }
                .into(),
            )
        })
        .with_provision(Ok(Some(Profile {
            mode: Mode::Local,
            root: dir.path().join("workspaces"),
            config_template: dir.path().join("unused-person.yaml"),
            account_config_template: Some(account),
            maint_dsn: None,
            data_template: None,
            env_extra: serde_json::Map::new(),
            account_env_extra: serde_json::Map::new(),
            engine_seed_dir: None,
        })));
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let browser = browser_api::app(
        state.clone(),
        dir.path(),
        browser_api::BrowserConfig {
            origin: SITE.into(),
            asset_dir: None,
            insecure_cookies: false,
            tours: false,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap();
    let router = app(state);
    let request = founder_request("founder", "founder-workspace");
    assert_eq!(
        post(
            &router,
            "workspace",
            None,
            founder_request("unused", "welcome")
        )
        .await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"code":"validation","message":"\"welcome\" can't be a workspace address",
                   "detail":{"suggestion":"welcome-2"}})
        )
    );
    let mut invalid_starter = request.clone();
    invalid_starter["input"]["entity_type"] = json!("person");
    assert_eq!(
        post(&router, "workspace", None, invalid_starter).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert!(
        pg::get_org(&client, "founder-workspace")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        client
            .query("SELECT id FROM erweb.users", &[])
            .await
            .unwrap()
            .is_empty()
    );
    client
        .batch_execute(
            "INSERT INTO erweb.invites (id,org,email,role,token_hash,invited_by,expires_at)
         VALUES ('offer','other','invitee@example.test','admin','offer-hash',
                 'owner@example.test',now()+interval '1 day')",
        )
        .await
        .unwrap();
    let (refused, detail) = post(
        &router,
        "workspace",
        None,
        founder_request("invitee", "another-workspace"),
    )
    .await;
    assert_eq!(refused, StatusCode::CONFLICT);
    assert_eq!(detail["detail"]["redirect"], "/join");
    verify_browser_invitation(&browser).await;
    let mut unsigned = browser_post(
        "/api/auth/signup/workspace",
        Some(&request["pending"]),
        request["input"].clone(),
    );
    unsigned.headers_mut().remove(header::ORIGIN);
    assert_eq!(
        browser_request(&browser, unsigned).await.0,
        StatusCode::FORBIDDEN
    );
    let (a, (code, headers, b)) = tokio::join!(
        post(&router, "workspace", None, request.clone()),
        browser_request(
            &browser,
            browser_post(
                "/api/auth/signup/workspace",
                Some(&request["pending"]),
                request["input"].clone(),
            )
        ),
    );
    assert_eq!(a.0, StatusCode::CREATED);
    assert_eq!(code, StatusCode::CREATED);
    assert_eq!(b, json!({"org":a.1["org"],"state":"provisioning"}));
    let cookie = browser_session(&headers);
    let token = cookie.strip_prefix("er_session=").unwrap();
    let landing = browser
        .clone()
        .oneshot(
            Request::get("/founder-workspace")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(landing.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(
        landing.headers()[header::LOCATION],
        "/welcome?org=founder-workspace"
    );

    let (code, resume) = browser_get(
        &browser,
        "/app-api/auth/onboarding/welcome?org=founder-workspace",
        cookie,
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(resume["workspace"]["email"], "founder@example.test");
    assert_eq!(resume["workspace"]["status"]["org"], "founder-workspace");
    assert_eq!(
        browser_get(
            &browser,
            "/api/auth/signup/status?org=founder-workspace",
            cookie
        )
        .await
        .1,
        resume["workspace"]["status"],
    );
    assert_eq!(
        post(
            &router,
            "workspace",
            None,
            founder_request("next", "next-workspace")
        )
        .await
        .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    let registry = client
        .query_one(
            "SELECT r.provision_job_id, m.role::text, u.terms_accepted_at IS NOT NULL AS accepted,
                (SELECT count(*) FROM erweb.org_credentials WHERE org = r.org) AS credentials,
                (SELECT count(*) FROM erweb.user_onboarding
                 WHERE org = r.org AND user_id = u.id AND tour_kind = 'founder') AS tours
         FROM erweb.orgs_registry r JOIN erweb.users u ON r.provisioned_by_user = u.id
         JOIN erweb.org_members m ON (m.org, m.user_id) = (r.org, u.id)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(registry.get::<_, &str>("role"), "admin");
    assert!(registry.get::<_, bool>("accepted"));
    assert_eq!(registry.get::<_, i64>("credentials"), 3);
    assert_eq!(registry.get::<_, i64>("tours"), 1);
    let workspace = pg::get_org(&client, "founder-workspace")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(workspace.record_allowance, Some(200));
    assert_eq!(workspace.plan.as_deref(), Some("free"));
    let dataset = pg::get_dataset(&client, &workspace.id, "default")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dataset.entity_type, "account");
    assert_eq!(dataset.active_config_version, Some(1));
    assert!(!dir.path().join("workspaces/founder-workspace").exists());
    let jobs = pg::list_jobs(&client, &workspace.id).await.unwrap();
    assert_eq!(jobs.len(), 1);
    let original_id = &jobs[0].id;
    assert_eq!(jobs[0].kind, "provision");
    assert_eq!(
        jobs[0].created_by.as_deref(),
        Some("user:founder@example.test")
    );
    assert_eq!(
        registry.get::<_, &str>("provision_job_id"),
        original_id.as_str()
    );

    pg::mark(&client, original_id, "failed").await.unwrap();
    assert_eq!(
        status(&router, token).await,
        (
            StatusCode::OK,
            json!({"org":"founder-workspace","phase":"keys_ready","failed":true})
        )
    );
    assert_eq!(
        post(
            &router,
            "resume",
            Some(a.1["session_token"].as_str().unwrap()),
            json!({"org":"founder-workspace"}),
        )
        .await,
        (
            StatusCode::OK,
            json!({
                "status":{"org":"founder-workspace","phase":"keys_ready","failed":true},
                "email":"founder@example.test",
                "person_name":"founder@example.test",
                "workspace_name":"Founder Workspace",
                "entity_type":"account",
                "resume_on_entry":true
            })
        )
    );
    let mut retry = browser_post(
        "/api/auth/signup/retry",
        None,
        json!({"org":"founder-workspace"}),
    );
    retry
        .headers_mut()
        .insert(header::COOKIE, cookie.parse().unwrap());
    assert_eq!(browser_request(&browser, retry).await.0, StatusCode::OK);
    let jobs = pg::list_jobs(&client, &workspace.id).await.unwrap();
    assert_eq!(jobs.len(), 2);
    assert_ne!(&jobs[0].id, original_id);
    assert_eq!(jobs[0].state, "queued");
    let current = client
        .query_one("SELECT provision_job_id FROM erweb.orgs_registry", &[])
        .await
        .unwrap();
    assert_eq!(current.get::<_, &str>(0), jobs[0].id);
    assert_eq!(status(&router, token).await.1["failed"], false);
}

async fn only_the_founder_reads_the_workspace_phases_as_provisioning_progresses() {
    let Some(db) = common::fresh_db("web_signup").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    for user in ["founder", "other"] {
        client
            .execute(
                "INSERT INTO erweb.users(id,email,display_name) VALUES ($1,$1||'@example.test',$1)",
                &[&user],
            )
            .await
            .unwrap();
        client.execute(
            "INSERT INTO erweb.sessions(id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",
            &[&user, &pg::hash_secret(user)],
        ).await.unwrap();
    }
    client.batch_execute(
        "INSERT INTO erweb.orgs_registry(org,display_name,provisioned_by_user,founded_by_subject,provision_state)
         VALUES ('founder-workspace','Founder workspace','founder','founder-google-subject','provisioning')",
    ).await.unwrap();
    let router = app(AppState::with_pg("operator-test".into(), db.dsn().into()));
    assert_eq!(status(&router, "other").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        post(
            &router,
            "resume",
            Some("other"),
            json!({"org":"founder-workspace"}),
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        status(&router, "unsigned").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status(&router, "founder").await,
        (
            StatusCode::OK,
            json!({"org":"founder-workspace","phase":"registered","failed":false})
        )
    );

    pg::ensure_org(&client, "founder-workspace", "test.yaml")
        .await
        .unwrap();
    assert_eq!(status(&router, "founder").await.1["phase"], "provisioning");
    let workspace = pg::get_org(&client, "founder-workspace")
        .await
        .unwrap()
        .unwrap();
    let dataset = pg::get_dataset(&client, &workspace.id, "default")
        .await
        .unwrap()
        .unwrap();
    let version = pg::create_config_version(
        &client,
        &workspace.id,
        Some(&dataset.id),
        "entity_type: person",
        "config-hash",
        "fixture",
    )
    .await
    .unwrap();
    pg::publish_config_version(
        &client,
        "founder-workspace",
        &dataset.id,
        version,
        None,
        true,
    )
    .await
    .unwrap();
    assert_eq!(status(&router, "founder").await.1["phase"], "dataset_ready");

    client
        .batch_execute(
            "INSERT INTO erweb.org_credentials(org,role,key_id,ciphertext,nonce)
         SELECT 'founder-workspace',role::erweb.org_role,role,'fixture','fixture'
         FROM unnest(ARRAY['viewer','steward','admin']) AS roles(role)",
        )
        .await
        .unwrap();
    assert_eq!(status(&router, "founder").await.1["phase"], "keys_ready");
    client
        .batch_execute(
            "UPDATE erweb.orgs_registry SET provision_state='ready' WHERE org='founder-workspace'",
        )
        .await
        .unwrap();
    assert_eq!(
        status(&router, "founder").await,
        (
            StatusCode::OK,
            json!({"org":"founder-workspace","phase":"active","failed":false})
        )
    );
}
