//! The browser and customer API share run intents and dataset pagination.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use er_server::{AppState, customer_api, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;
use crate::pg_browser_datasets::{browser, call};

const ORIGIN: &str = "https://example.test";
const WEB_JOBS: &str = "/api/orgs/alpha/datasets/default/jobs";
const WEB_SUBMIT: &str = "/api/orgs/alpha/datasets/default/jobs/submit";
const API_JOBS: &str = "/v1/orgs/alpha/datasets/default/jobs";
const UI_INTENT: &str = "fixture-first-run";
const CONFIG: &str = include_str!("../../er-config/tests/fixtures/default.yaml");

async fn submit(
    router: &Router,
    path: &str,
    key: Option<(&str, &str)>,
    json: &Value,
) -> (StatusCode, bool, Value) {
    let mut request = Request::post(path).header(header::CONTENT_TYPE, "application/json");
    request = if let Some((bearer, request_key)) = key {
        request
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .header("Idempotency-Key", request_key)
    } else {
        request
            .header(header::COOKIE, "er_session=steward")
            .header(header::ORIGIN, ORIGIN)
    };
    let response = router
        .clone()
        .oneshot(request.body(Body::from(json.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let replayed = response
        .headers()
        .get("Idempotent-Replayed")
        .is_some_and(|value| value == "true");
    let bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    (status, replayed, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
// Exercise replay, dataset selection and lifecycle in the same workspace history.
#[allow(clippy::too_many_lines)]
async fn run_intents_are_durable_and_lists_are_paginated_within_the_dataset() {
    let Some(db) = common::fresh_db("browser_jobs").await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute(
        "INSERT INTO public.orgs (id,name,config_path,state) VALUES ('alpha-id','alpha','/fixture/alpha','active'),('beta-id','beta','/fixture/beta','active');
         INSERT INTO public.datasets (id,org_id,name,config_path,state) VALUES ('first-id','alpha-id','default','/fixture/alpha','active'),('second-id','alpha-id','other','/fixture/other','active');
         INSERT INTO erweb.users (id,email,display_name) VALUES ('steward','steward@example.test','Steward'),('viewer','viewer@example.test','Viewer');
         INSERT INTO erweb.org_members (user_id,org,role) VALUES ('steward','alpha','steward'),('viewer','alpha','viewer');"
    ).await.unwrap();
    for actor in ["steward", "viewer"] {
        client.execute("INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",&[&actor,&pg::hash_secret(actor)]).await.unwrap();
    }
    let config = format!("{CONFIG}\nsegments:\n  from_crm: \"source_system = 'crm'\"\n");
    let version = pg::create_config_version(
        &client,
        "alpha-id",
        Some("first-id"),
        &config,
        "fixture",
        "operator",
    )
    .await
    .unwrap();
    pg::publish_config_version(&client, "alpha", "first-id", version, None, true)
        .await
        .unwrap();
    let (_, key) = pg::issue_key(&client, "alpha-id", "steward").await.unwrap();
    let state = AppState::with_pg("fixture-operator".into(), db.dsn().into())
        .with_accepted_config_pin_writes(true);
    let web = browser(state.clone(), dir.path(), false);
    let api = customer_api::app(state);
    let qualified_key = format!("ui:{UI_INTENT}");
    let bearer = Some((key.as_str(), qualified_key.as_str()));
    let clicked = json!({"kind":"run_all_full","intent":UI_INTENT,"params":{"skip_ingest":true,"segment":"from_crm"}});
    let customer =
        json!({"kind":"run_all_full","segment":"from_crm","params":{"skip_ingest":true}});

    assert_eq!(
        call(
            &web,
            Method::POST,
            WEB_SUBMIT,
            Some("viewer"),
            Some(ORIGIN),
            clicked.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &web,
            Method::POST,
            WEB_SUBMIT,
            Some("steward"),
            None,
            clicked.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (browser_first, customer_first) = tokio::join!(
        submit(&web, WEB_SUBMIT, None, &clicked),
        submit(&api, API_JOBS, bearer, &customer),
    );
    assert_eq!(browser_first.0, StatusCode::ACCEPTED, "{browser_first:?}");
    assert_eq!(customer_first.0, StatusCode::ACCEPTED, "{customer_first:?}");
    assert_ne!(browser_first.1, customer_first.1);
    assert_eq!(browser_first.2, customer_first.2);
    let job = &browser_first.2;
    let id = job["id"].as_str().unwrap();
    assert_eq!(
        job["params"],
        json!({"accepted_config_version":1,"segment":"from_crm","skip_ingest":true})
    );
    for (path, changed) in [
        (WEB_SUBMIT, json!({"kind":"train","intent":UI_INTENT})),
        (
            "/api/orgs/alpha/datasets/other/jobs/submit",
            clicked.clone(),
        ),
    ] {
        let conflict = submit(&web, path, None, &changed).await;
        assert_eq!(conflict.0, StatusCode::CONFLICT, "{conflict:?}");
        assert_eq!(conflict.2["code"], "conflict");
    }
    let other = submit(
        &web,
        "/api/orgs/alpha/datasets/other/jobs/submit",
        None,
        &json!({"kind":"train","intent":"fixture-other-run"}),
    )
    .await;
    assert_eq!(other.0, StatusCode::ACCEPTED, "{other:?}");
    let listed = call(
        &web,
        Method::GET,
        &format!("{WEB_JOBS}?state=queued&limit=1"),
        Some("viewer"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(listed.0, StatusCode::OK);
    assert_eq!(listed.1, json!([job]));
    let listed = call(
        &api,
        Method::GET,
        &format!("{API_JOBS}?state=queued&limit=1"),
        Some(&key),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(listed.1["jobs"], json!([job]));
    let wrong_dataset = call(
        &web,
        Method::GET,
        &format!("/api/orgs/alpha/datasets/other/jobs/{id}"),
        Some("viewer"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(wrong_dataset.0, StatusCode::NOT_FOUND);
    let ledger = call(
        &web,
        Method::GET,
        &format!("{WEB_JOBS}/{id}/tasks"),
        Some("viewer"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(ledger, (StatusCode::OK, json!({"tasks":[]})));

    let counts = client.query_one(
        "SELECT (SELECT count(*) FROM public.jobs WHERE kind='run_all_full') AS jobs,
                (SELECT count(*) FROM public.audit_log WHERE action='job.submit' AND detail->>'job_id'=$1) AS audit", &[&id],
    ).await.unwrap();
    assert_eq!(counts.get::<_, i64>("jobs"), 1);
    assert_eq!(counts.get::<_, i64>("audit"), 1);
    client
        .execute(
            "UPDATE public.datasets SET state='suspended' WHERE id='first-id'",
            &[],
        )
        .await
        .unwrap();
    let replay = submit(&web, WEB_SUBMIT, None, &clicked).await;
    assert_eq!(replay, (StatusCode::ACCEPTED, true, job.clone()));
    let new = submit(
        &web,
        WEB_SUBMIT,
        None,
        &json!({"kind":"train","intent":"fixture-after-suspend"}),
    )
    .await;
    assert_eq!(new.0, StatusCode::CONFLICT, "{new:?}");
    assert_eq!(new.2["code"], "dataset_not_active");
}
