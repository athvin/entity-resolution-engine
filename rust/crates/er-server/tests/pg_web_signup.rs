//! Founder provisioning phases reflect rows in the web and control stores.
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    routing::{get, post as post_route},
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

const TEST_SECRET: &str = "founder-signup-test-only-cookie-key-base";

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
    let (a, b) = tokio::join!(
        post(&router, "workspace", None, request.clone()),
        post(&router, "workspace", None, request),
    );
    assert_eq!(a.0, StatusCode::CREATED);
    assert_eq!(b.0, StatusCode::CREATED);
    assert_eq!(a.1["org"], b.1["org"]);
    let token = a.1["session_token"].as_str().unwrap();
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
            Some(b.1["session_token"].as_str().unwrap()),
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
    assert_eq!(
        post(
            &router,
            "retry",
            Some(token),
            json!({"org":"founder-workspace"})
        )
        .await
        .0,
        StatusCode::OK
    );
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
