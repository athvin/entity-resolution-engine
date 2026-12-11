//! The browser and customer API share dataset provisioning and its durable receipt.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use er_server::provision::{Mode, Profile};
use er_server::{AppState, browser_api, customer_api, pg};
use serde_json::{Value, json};
use std::path::Path;
use tower::ServiceExt;

use crate::common;

const ORIGIN: &str = "https://example.test";
const DATASETS: &str = "/api/orgs/alpha/datasets";
const API_DATASETS: &str = "/v1/orgs/alpha/datasets";

pub(super) async fn call(
    router: &Router,
    method: Method,
    path: &str,
    actor: Option<&str>,
    origin: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(actor) = actor {
        request = if path.starts_with("/v1/") {
            request.header(header::AUTHORIZATION, format!("Bearer {actor}"))
        } else {
            request.header(header::COOKIE, format!("er_session={actor}"))
        };
    }
    if let Some(origin) = origin {
        request = request.header(header::ORIGIN, origin);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

pub(super) fn browser(state: AppState, directory: &Path, tours: bool) -> Router {
    browser_api::app(
        state,
        directory,
        browser_api::BrowserConfig {
            asset_dir: None,
            origin: ORIGIN.into(),
            insecure_cookies: false,
            tours,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn signed_dataset_lifecycle_reuses_the_customer_operation_and_commits_once() {
    let Some(db) = common::fresh_db("browser_datasets").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute(
        "INSERT INTO public.orgs (id,name,config_path) VALUES ('alpha-id','alpha','/fixture/alpha'),('beta-id','beta','/fixture/beta');
         INSERT INTO public.datasets (id,org_id,name,config_path) VALUES ('dataset-a','alpha-id','default','/fixture/alpha'),('dataset-b','beta-id','default','/fixture/beta');
         INSERT INTO erweb.users (id,email,display_name) VALUES ('admin','admin@example.test','Admin'),('viewer','viewer@example.test','Viewer');
         INSERT INTO erweb.org_members (user_id,org,role) VALUES ('admin','alpha','admin'),('viewer','alpha','viewer');"
    ).await.unwrap();
    for actor in ["admin", "viewer"] {
        client.execute("INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",&[&actor,&pg::hash_secret(actor)]).await.unwrap();
    }
    let (_, api_key) = pg::issue_key(&client, "alpha-id", "admin").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"));
    let profile = Profile {
        mode: Mode::Local,
        root: root.path().join("tenants"),
        config_template: fixtures.join("../er-cli/tests/fixtures/test.yaml"),
        account_config_template: Some(
            fixtures.join("../../../fixtures/static/acct_10/config.yaml"),
        ),
        maint_dsn: None,
        data_template: None,
        env_extra: serde_json::Map::new(),
        account_env_extra: serde_json::Map::new(),
        engine_seed_dir: None,
    };
    let state = AppState::with_pg("fixture-operator".into(), db.dsn().to_owned())
        .with_provision(Ok(Some(profile.clone())));
    let web = browser(state.clone(), root.path(), true);
    let tours_off = browser(state.clone(), root.path(), false);
    let customer = customer_api::app(state);
    let default = format!("{DATASETS}/default");

    for (method, path, actor, origin, status) in [
        (Method::GET, DATASETS, None, None, StatusCode::UNAUTHORIZED),
        (
            Method::POST,
            DATASETS,
            Some("admin"),
            None,
            StatusCode::FORBIDDEN,
        ),
        (
            Method::POST,
            DATASETS,
            Some("viewer"),
            Some(ORIGIN),
            StatusCode::FORBIDDEN,
        ),
        (
            Method::PATCH,
            default.as_str(),
            Some("viewer"),
            Some(ORIGIN),
            StatusCode::FORBIDDEN,
        ),
        (
            Method::GET,
            "/api/orgs/beta/datasets/default",
            Some("admin"),
            None,
            StatusCode::NOT_FOUND,
        ),
    ] {
        assert_eq!(
            call(&web, method, path, actor, origin, Value::Null).await.0,
            status
        );
    }
    let listed = call(
        &web,
        Method::GET,
        DATASETS,
        Some("viewer"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(listed.0, StatusCode::OK);
    assert_eq!(listed.1[0]["name"], "default");
    for invalid in [
        json!({"name":"settings"}),
        json!({"name":"allowance","sample":true}),
        json!({"name":"no-null","entity_type":null}),
    ] {
        assert_eq!(
            call(
                &web,
                Method::POST,
                DATASETS,
                Some("admin"),
                Some(ORIGIN),
                invalid
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let sample = json!({"name":"meridian-sample","sample":true});
    assert_eq!(
        call(
            &tours_off,
            Method::POST,
            DATASETS,
            Some("admin"),
            Some(ORIGIN),
            sample.clone()
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let spoofed = json!({"name":"meridian-sample","sample":true,"allow_tour_sample":true});
    assert_eq!(
        call(
            &customer,
            Method::POST,
            API_DATASETS,
            Some(&api_key),
            None,
            spoofed
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &web,
            Method::POST,
            DATASETS,
            Some("admin"),
            Some(ORIGIN),
            sample
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    let sample = pg::get_dataset(&client, "alpha-id", "meridian-sample")
        .await
        .unwrap()
        .unwrap();
    assert!(sample.sample);

    // Hold both requests at the conflicting insert, after the advisory read.
    let observer = pg::connect(db.dsn()).await.unwrap();
    let lock = client.transaction().await.unwrap();
    lock.batch_execute("LOCK TABLE public.datasets IN SHARE MODE")
        .await
        .unwrap();
    let browser_request = tokio::spawn(async move {
        let body = json!({"name":"parallel","display_name":"  Parallel  ","entity_type":"account","config_path":"/fixture/ignored"});
        let result = call(
            &web,
            Method::POST,
            DATASETS,
            Some("admin"),
            Some(ORIGIN),
            body,
        )
        .await;
        (web, result)
    });
    let customer_request = tokio::spawn(async move {
        call(
            &customer,
            Method::POST,
            API_DATASETS,
            Some(&api_key),
            None,
            json!({"name":"parallel","display_name":"Parallel","entity_type":"account"}),
        )
        .await
    });
    common::wait_for_database_locks(&observer, 2).await;
    lock.commit().await.unwrap();
    let (web, from_browser) = browser_request.await.unwrap();
    let from_customer = customer_request.await.unwrap();
    let (receipt, refused) = if from_browser.0 == StatusCode::ACCEPTED {
        (from_browser, from_customer)
    } else {
        (from_customer, from_browser)
    };
    assert_eq!(receipt.0, StatusCode::ACCEPTED, "{receipt:?}");
    assert_eq!(refused.0, StatusCode::CONFLICT, "{refused:?}");
    let parallel = pg::get_dataset(&client, "alpha-id", "parallel")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(parallel.entity_type, "account");
    assert_eq!(parallel.display_name.as_deref(), Some("Parallel"));
    assert_eq!(parallel.active_config_version, Some(1));
    let config = pg::get_config_version(&client, &parallel.id, 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(config.state, "published");
    assert_eq!(
        std::fs::read_to_string(&parallel.config_path).unwrap(),
        config.yaml
    );
    let jobs = client
        .query(
            "SELECT id FROM public.jobs WHERE dataset_id=$1 AND kind='dataset_provision'",
            &[&parallel.id],
        )
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(receipt.1["job_id"], jobs[0].get::<_, &str>(0));

    // A failed job insert must roll back the dataset, so the same name can be retried.
    client.batch_execute("CREATE FUNCTION public.fixture_refuse_dataset_job() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture job refusal'; END; $$; CREATE TRIGGER fixture_refuse_dataset_job BEFORE INSERT ON public.jobs FOR EACH ROW WHEN (NEW.kind='dataset_provision') EXECUTE FUNCTION public.fixture_refuse_dataset_job();").await.unwrap();
    let retry = json!({"name":"recoverable"});
    let request = call(
        &web,
        Method::POST,
        DATASETS,
        Some("admin"),
        Some(ORIGIN),
        retry.clone(),
    )
    .await;
    assert_eq!(request.0, StatusCode::BAD_GATEWAY, "{request:?}");
    assert!(
        pg::get_dataset(&client, "alpha-id", "recoverable")
            .await
            .unwrap()
            .is_none()
    );
    client
        .batch_execute("DROP TRIGGER fixture_refuse_dataset_job ON public.jobs")
        .await
        .unwrap();
    assert_eq!(
        call(
            &web,
            Method::POST,
            DATASETS,
            Some("admin"),
            Some(ORIGIN),
            retry
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );

    let renamed = call(
        &web,
        Method::PATCH,
        &default,
        Some("admin"),
        Some(ORIGIN),
        json!({"display_name":"  New name  "}),
    )
    .await;
    assert_eq!(renamed.1["display_name"], "New name");
    assert_eq!(
        call(
            &web,
            Method::PATCH,
            &default,
            Some("admin"),
            Some(ORIGIN),
            json!({})
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let cleared = call(
        &web,
        Method::PATCH,
        &default,
        Some("admin"),
        Some(ORIGIN),
        json!({"display_name":null}),
    )
    .await;
    assert_eq!(cleared.0, StatusCode::OK);
    assert!(cleared.1["display_name"].is_null());
    for (path, state) in [("suspend", "suspended"), ("resume", "active")] {
        let response = call(
            &web,
            Method::POST,
            &format!("{default}/{path}"),
            Some("admin"),
            Some(ORIGIN),
            Value::Null,
        )
        .await;
        assert_eq!(response.0, StatusCode::OK, "{response:?}");
        assert_eq!(response.1["state"], state);
    }
    verify_staff_audit(&web, &client, &default).await;
}

async fn verify_staff_audit(web: &Router, client: &tokio_postgres::Client, default: &str) {
    client
        .batch_execute(
            "INSERT INTO erweb.users (id,email,display_name,is_super_admin)
         VALUES ('staff','staff@example.test','Staff',true);",
        )
        .await
        .unwrap();
    client.execute(
        "INSERT INTO erweb.sessions
         (id,user_id,token_hash,expires_at,impersonating_org,impersonated_role,impersonation_expires_at)
         VALUES ('staff-session','staff',$1,now()+interval '1 hour','alpha','admin',now()+interval '30 minutes');",
        &[&pg::hash_secret("staff")],
    ).await.unwrap();

    let suspended = format!("{default}/suspend");
    let resumed = format!("{default}/resume");
    let create = json!({"name":"staff-created"});
    let rename = json!({"display_name":"Staff label"});
    client.batch_execute(
        "CREATE FUNCTION erweb.fixture_refuse_staff_event() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'fixture staff audit refusal'; END; $$;
         CREATE TRIGGER fixture_refuse_staff_event BEFORE INSERT ON erweb.audit FOR EACH ROW
         WHEN (NEW.action='impersonated.mutation') EXECUTE FUNCTION erweb.fixture_refuse_staff_event();",
    ).await.unwrap();
    for (method, path, body) in [
        (Method::POST, DATASETS, create.clone()),
        (Method::PATCH, default, rename.clone()),
        (Method::POST, suspended.as_str(), Value::Null),
    ] {
        assert_eq!(
            call(web, method, path, Some("staff"), Some(ORIGIN), body)
                .await
                .0,
            StatusCode::BAD_GATEWAY,
        );
    }
    let unchanged = pg::get_dataset(client, "alpha-id", "default")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unchanged.state, "active");
    assert!(unchanged.display_name.is_none());
    assert!(
        pg::get_dataset(client, "alpha-id", "staff-created")
            .await
            .unwrap()
            .is_none()
    );
    client
        .batch_execute("DROP TRIGGER fixture_refuse_staff_event ON erweb.audit")
        .await
        .unwrap();

    for (method, path, body, expected) in [
        (Method::POST, DATASETS, create, StatusCode::ACCEPTED),
        (Method::PATCH, default, rename, StatusCode::OK),
        (
            Method::POST,
            suspended.as_str(),
            Value::Null,
            StatusCode::OK,
        ),
        (Method::POST, resumed.as_str(), Value::Null, StatusCode::OK),
        (
            Method::POST,
            resumed.as_str(),
            Value::Null,
            StatusCode::CONFLICT,
        ),
    ] {
        let response = call(web, method, path, Some("staff"), Some(ORIGIN), body).await;
        assert_eq!(response.0, expected, "{response:?}");
    }
    let rows = client
        .query(
            "SELECT user_id, session_id, acting_org, acting_role, detail FROM erweb.audit
         WHERE action='impersonated.mutation' ORDER BY detail->>'path'",
            &[],
        )
        .await
        .unwrap();
    let routes = [
        json!({"method":"POST","path":"/v1/orgs/alpha/datasets"}),
        json!({"method":"PATCH","path":"/v1/orgs/alpha/datasets/default"}),
        json!({"method":"POST","path":"/v1/orgs/alpha/datasets/default/resume"}),
        json!({"method":"POST","path":"/v1/orgs/alpha/datasets/default/suspend"}),
    ];
    assert_eq!(rows.len(), routes.len());
    for (row, detail) in rows.iter().zip(routes) {
        assert_eq!(row.get::<_, &str>("user_id"), "staff");
        assert_eq!(row.get::<_, &str>("session_id"), "staff-session");
        assert_eq!(row.get::<_, &str>("acting_org"), "alpha");
        assert_eq!(row.get::<_, &str>("acting_role"), "admin");
        assert_eq!(row.get::<_, Value>("detail"), detail);
    }
}

#[tokio::test]
async fn signed_workspace_landing_checks_live_datasets_and_privacy_preferences() {
    let Some(db) = common::fresh_db("browser_workspace_landing").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.orgs (id,name,config_path)
               VALUES ('alpha-land','alpha','/fixture/alpha');
             INSERT INTO erweb.users (id,email,display_name)
               VALUES ('lander','lander@example.test','Lander');
             INSERT INTO erweb.org_members (user_id,org,role)
               VALUES ('lander','alpha','viewer');",
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at)
               VALUES ('landing-session','lander',$1,now()+interval '1 hour')",
            &[&pg::hash_secret("landing-token")],
        )
        .await
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("index.html"),
        "<main>Workspace</main>",
    )
    .unwrap();
    let web = browser(
        AppState::with_pg("fixture-operator".into(), db.dsn().to_owned()),
        directory.path(),
        false,
    );
    let visit = |cookie: &str| {
        web.clone().oneshot(
            Request::get("/alpha")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
    };
    let unsigned = visit("").await.unwrap();
    assert_eq!(unsigned.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(unsigned.headers()[header::LOCATION], "/login?next=%2Falpha");
    let session = "er_session=landing-token";
    let empty = visit(session).await.unwrap();
    assert_eq!(empty.headers()[header::LOCATION], "/alpha/datasets/new");

    client
        .batch_execute(
            "INSERT INTO public.datasets (id,org_id,name,config_path,state)
               VALUES ('landing-one','alpha-land','daily','/fixture/alpha','suspended'),
                      ('landing-doomed','alpha-land','obsolete','/fixture/alpha','purging');",
        )
        .await
        .unwrap();
    let only = visit(session).await.unwrap();
    assert_eq!(only.headers()[header::LOCATION], "/alpha/daily/dashboard");

    client
        .batch_execute(
            "INSERT INTO public.datasets (id,org_id,name,config_path,state)
               VALUES ('landing-two','alpha-land','weekly','/fixture/alpha','active');",
        )
        .await
        .unwrap();
    for (cookie, path) in [
        (
            "er_session=landing-token; er_privacy_v1=both+pages; er_last_ds_alpha=week%6Cy",
            "/alpha/weekly/dashboard",
        ),
        (
            "er_session=landing-token; er_privacy_v1=essential; er_last_ds_alpha=weekly",
            "/alpha/datasets",
        ),
        (
            "er_session=landing-token; er_privacy_v1=dataset; er_last_ds_alpha=obsolete",
            "/alpha/datasets",
        ),
    ] {
        let reply = visit(cookie).await.unwrap();
        assert_eq!(reply.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(reply.headers()[header::LOCATION], path);
        assert_eq!(reply.headers()[header::CACHE_CONTROL], "no-store");
    }
}
