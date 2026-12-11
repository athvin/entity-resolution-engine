//! Signed configuration workflow and a model response racing a publication.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::{Json, Router, routing::post};
use er_server::{AppState, customer_api, pg};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::common;
use crate::pg_browser_datasets::{browser, call};

const ORIGIN: &str = "https://example.test";
const WEB_CONFIG: &str = "/api/orgs/alpha/datasets/default/config";
const WEB_VERSIONS: &str = "/api/orgs/alpha/datasets/default/config/versions";
const WEB_STARTER: &str = "/api/orgs/alpha/datasets/default/config/starter";
const WEB_EXPLAIN: &str = "/api/orgs/alpha/datasets/default/config/explain";
const WEB_AUTHOR: &str = "/api/orgs/alpha/datasets/default/config/draft-from-prose";
const API_CONFIG: &str = "/v1/orgs/alpha/datasets/default/config";
const ACCOUNT_CONFIG: &str = "/v1/orgs/alpha/datasets/accounts/config";
const PERSON_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const ACCOUNT_YAML: &str = include_str!("../../../../fixtures/static/acct_10/config.yaml");

#[derive(Default)]
struct ModelStub {
    calls: AtomicUsize,
    waiting: Notify,
    answer: Notify,
}

async fn model(
    State(stub): State<Arc<ModelStub>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["x-api-key"], "fixture-model-key");
    let call = stub.calls.fetch_add(1, Ordering::SeqCst);
    let prompt = body["system"].to_string();
    let answer = if prompt.contains("You explain one configuration rule") {
        assert!(body["messages"].to_string().contains("auto_merge: 0.95"));
        assert!(!body["messages"].to_string().contains("sources:"));
        json!({"explanation":"Pairs above the threshold merge automatically."})
    } else if prompt.contains("COMPLETE updated YAML document") {
        let instruction = body["messages"].to_string();
        let yaml = if instruction.contains("Keep the published rules") {
            PERSON_YAML.to_owned()
        } else {
            assert!(instruction.contains("Raise the automatic merge threshold"));
            PERSON_YAML.replace("auto_merge: 0.95", "auto_merge: 0.98")
        };
        json!({"yaml":yaml,"summary":"Reviewed the automatic merge threshold."})
    } else {
        assert!(prompt.contains(if call == 1 { "account" } else { "person" }));
        assert!(!prompt.contains("storage:"));
        if call == 2 {
            stub.waiting.notify_one();
            stub.answer.notified().await;
        }
        json!({
            "yaml": "thresholds: {auto_merge: 0.97, review_low: 0.60}",
            "summary": "Increase the automatic merge threshold."
        })
    };
    Json(json!({
        "id":"msg_fixture", "type":"message", "role":"assistant",
        "model":"fixture-model", "stop_reason":"end_turn",
        "content":[{"type":"text","text":answer.to_string()}],
        "usage":{"input_tokens":40,"output_tokens":20}
    }))
}

async fn read(router: &Router, path: &str, actor: &str) -> (StatusCode, Value) {
    call(router, Method::GET, path, Some(actor), None, Value::Null).await
}

async fn write(router: &Router, path: &str, actor: &str, body: Value) -> (StatusCode, Value) {
    call(router, Method::POST, path, Some(actor), Some(ORIGIN), body).await
}

#[tokio::test]
// Keep the access, edits and publication in one version history.
#[allow(clippy::too_many_lines)]
async fn signed_config_history_and_starters_share_the_customer_registry() {
    let Some(db) = common::fresh_db("browser_config").await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let config_file = dir.path().join("person.yaml");
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.execute(
        "INSERT INTO public.orgs (id,name,config_path,state) VALUES ('alpha-id','alpha',$1,'active'),('beta-id','beta',$1,'active')",
        &[&config_file.to_str().unwrap()],
    ).await.unwrap();
    client
        .execute(
            "INSERT INTO public.datasets (id,org_id,name,entity_type,config_path,state) VALUES
            ('person-id','alpha-id','default','person',$1,'provisioning'),
            ('account-id','alpha-id','accounts','account',$1,'active')",
            &[&config_file.to_str().unwrap()],
        )
        .await
        .unwrap();
    client.batch_execute(
        "INSERT INTO erweb.users (id,email,display_name) VALUES ('admin','admin@example.test','Admin'),('viewer','viewer@example.test','Viewer');
         INSERT INTO erweb.org_members (user_id,org,role) VALUES ('admin','alpha','admin'),('viewer','alpha','viewer');"
    ).await.unwrap();
    for actor in ["admin", "viewer"] {
        client.execute("INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",&[&actor,&pg::hash_secret(actor)]).await.unwrap();
    }
    for (dataset, yaml) in [("person-id", PERSON_YAML), ("account-id", ACCOUNT_YAML)] {
        let version = pg::create_config_version(
            &client,
            "alpha-id",
            Some(dataset),
            yaml,
            "fixture",
            "operator",
        )
        .await
        .unwrap();
        pg::publish_config_version(&client, "alpha-id", dataset, version, None, false)
            .await
            .unwrap();
    }
    let (_, key) = pg::issue_key(&client, "alpha-id", "admin").await.unwrap();

    let stub = Arc::new(ModelStub::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model_url = format!("http://{}", listener.local_addr().unwrap());
    let model_api = Router::new()
        .route("/v1/messages", post(model))
        .with_state(stub.clone());
    let model_task = tokio::spawn(async move { axum::serve(listener, model_api).await.unwrap() });
    let state =
        AppState::with_pg("fixture-operator".into(), db.dsn().to_owned()).with_web_ai(|key| {
            match key {
                "ANTHROPIC_API_KEY" => Some("fixture-model-key".into()),
                "ANTHROPIC_BASE_URL" => Some(model_url.clone()),
                "ERWEB_ASSISTANT_MODEL" => Some("fixture-model".into()),
                _ => None,
            }
        });
    let web = browser(state.clone(), dir.path(), false);
    let api = customer_api::app(state);

    assert_eq!(
        read(&web, WEB_CONFIG, "garbage").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        read(&web, "/api/orgs/beta/datasets/default/config", "viewer")
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        read(&web, &format!("{WEB_VERSIONS}/missing"), "viewer")
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        read(&web, WEB_CONFIG, "viewer").await,
        read(&api, API_CONFIG, &key).await
    );
    assert_eq!(read(&web, WEB_VERSIONS, "viewer").await.1[0]["version"], 1);
    assert_eq!(
        call(
            &web,
            Method::POST,
            WEB_VERSIONS,
            Some("admin"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        write(&web, WEB_VERSIONS, "viewer", Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
    for yaml in ["[invalid".into(), "#".repeat(512 * 1024 + 1)] {
        let (status, body) = write(&web, WEB_VERSIONS, "admin", json!({"yaml":yaml})).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["code"], "validation");
    }

    let edited = PERSON_YAML.replace("auto_merge: 0.95", "auto_merge: 0.96");
    let (status, receipt) = write(&web, WEB_VERSIONS, "admin", json!({"yaml": edited})).await;
    assert_eq!(status, StatusCode::CREATED, "{receipt}");
    assert_eq!(receipt["version"], 2);
    let visible = read(&api, &format!("{API_CONFIG}/versions/2"), &key).await;
    assert_eq!(
        visible,
        read(&web, &format!("{WEB_VERSIONS}/2"), "viewer").await
    );
    assert_eq!(visible.1["created_by"], "user:admin@example.test");
    assert_eq!(visible.1["state"], "draft");
    let publish = format!("{WEB_VERSIONS}/2/publish");
    assert_eq!(
        write(&web, &publish, "viewer", Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        write(&web, &publish, "admin", Value::Null).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(read(&api, API_CONFIG, &key).await.1["version"], 1);
    client
        .execute(
            "UPDATE public.datasets SET state='active' WHERE id='person-id'",
            &[],
        )
        .await
        .unwrap();
    let (status, published) = write(&web, &publish, "admin", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{published}");
    assert_eq!(published["version"], 2);
    assert_eq!(published["tier"], "A");

    assert_eq!(
        write(&web, WEB_STARTER, "viewer", Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &web,
            Method::POST,
            WEB_STARTER,
            Some("admin"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
    for (path, config, version) in [
        (WEB_STARTER, API_CONFIG, 2),
        (
            "/api/orgs/alpha/datasets/accounts/config/starter",
            ACCOUNT_CONFIG,
            1,
        ),
    ] {
        let (status, reply) = write(&web, path, "admin", Value::Null).await;
        assert_eq!(status, StatusCode::CREATED, "{reply}");
        assert_eq!(reply["version"]["version"], version + 1);
        assert_eq!(reply["version"]["state"], "draft");
        let (_, active) = read(&api, config, &key).await;
        assert_eq!(active["version"], version);
        let (_, draft) = read(&api, &format!("{config}/versions/{}", version + 1), &key).await;
        let active: serde_norway::Mapping =
            serde_norway::from_str(active["yaml"].as_str().unwrap()).unwrap();
        let mut draft: serde_norway::Mapping =
            serde_norway::from_str(draft["yaml"].as_str().unwrap()).unwrap();
        assert_ne!(draft["thresholds"], active["thresholds"]);
        draft.insert("thresholds".into(), active["thresholds"].clone());
        assert_eq!(draft, active);
    }

    let waiting = tokio::spawn({
        let web = web.clone();
        async move { write(&web, WEB_STARTER, "admin", Value::Null).await }
    });
    tokio::time::timeout(Duration::from_secs(10), stub.waiting.notified())
        .await
        .unwrap();
    let (status, published) = write(
        &web,
        &format!("{WEB_VERSIONS}/3/publish"),
        "admin",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    stub.answer.notify_one();
    let (status, refusal) = waiting.await.unwrap();
    assert_eq!(status, StatusCode::CONFLICT, "{refusal}");
    assert_eq!(refusal["code"], "conflict");
    assert_eq!(read(&api, API_CONFIG, &key).await.1["version"], 3);
    assert_eq!(
        read(&web, WEB_VERSIONS, "viewer")
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(stub.calls.load(Ordering::SeqCst), 3);
    verify_staff_config_audit(&web, &client, &config_file).await;
    assert_eq!(stub.calls.load(Ordering::SeqCst), 4);
    verify_model_drafts(&web, &api, &key, &stub).await;
    model_task.abort();
}

async fn verify_model_drafts(web: &Router, api: &Router, key: &str, stub: &ModelStub) {
    let explanation = json!({"block":"thresholds","rule":"auto_merge: 0.95"});
    let authoring = json!({"instruction":"Raise the automatic merge threshold"});
    assert_eq!(
        write(web, WEB_AUTHOR, "viewer", authoring.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            web,
            Method::POST,
            WEB_EXPLAIN,
            Some("viewer"),
            None,
            explanation.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(stub.calls.load(Ordering::SeqCst), 4);
    let (status, body) = write(web, WEB_EXPLAIN, "viewer", explanation).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["explanation"],
        "Pairs above the threshold merge automatically."
    );
    let unchanged = json!({"instruction":"Keep the published rules"});
    let (status, body) = write(web, WEB_AUTHOR, "admin", unchanged).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["drafted"], false);
    assert_eq!(body["reason"], "Reviewed the automatic merge threshold.");
    assert_eq!(
        read(web, &format!("{WEB_VERSIONS}/6"), "admin").await.0,
        StatusCode::NOT_FOUND
    );
    let (status, body) = write(web, WEB_AUTHOR, "admin", authoring).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["version"]["version"], 6);
    assert_eq!(body["version"]["state"], "draft");
    assert_eq!(read(api, API_CONFIG, key).await.1["version"], 4);
    let (status, body) = read(api, &format!("{API_CONFIG}/versions/6"), key).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["yaml"].as_str().unwrap().contains("auto_merge: 0.98"));
    assert_eq!(stub.calls.load(Ordering::SeqCst), 7);
}

async fn verify_staff_config_audit(
    web: &Router,
    client: &tokio_postgres::Client,
    config_file: &std::path::Path,
) {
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

    let edited = json!({"yaml":PERSON_YAML});
    let refuse_audit = "CREATE TRIGGER fixture_refuse_config_audit BEFORE INSERT ON erweb.audit
         FOR EACH ROW WHEN (NEW.action='impersonated.mutation')
         EXECUTE FUNCTION erweb.fixture_refuse_config_event();";
    let allow_audit = "DROP TRIGGER fixture_refuse_config_audit ON erweb.audit";
    client.batch_execute(
        "CREATE FUNCTION erweb.fixture_refuse_config_event() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'fixture config audit refusal'; END; $$;",
    ).await.unwrap();
    client.batch_execute(refuse_audit).await.unwrap();
    assert_eq!(
        write(web, WEB_VERSIONS, "staff", edited.clone()).await.0,
        StatusCode::BAD_GATEWAY
    );
    assert!(
        pg::get_config_version(client, "person-id", 4)
            .await
            .unwrap()
            .is_none()
    );
    client.batch_execute(allow_audit).await.unwrap();
    let (status, draft) = write(web, WEB_VERSIONS, "staff", edited).await;
    assert_eq!(status, StatusCode::CREATED, "{draft}");
    assert_eq!(draft["version"], 4);
    let publish = format!("{WEB_VERSIONS}/4/publish");

    let before = std::fs::read(config_file).unwrap();
    client.batch_execute(refuse_audit).await.unwrap();
    assert_eq!(
        write(web, &publish, "staff", Value::Null).await.0,
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(std::fs::read(config_file).unwrap(), before);
    assert_eq!(read(web, WEB_CONFIG, "viewer").await.1["version"], 3);
    client.batch_execute(allow_audit).await.unwrap();
    let (status, published) = write(web, &publish, "staff", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{published}");
    assert_eq!(published["version"], 4);

    let (status, starter) = write(web, WEB_STARTER, "staff", Value::Null).await;
    assert_eq!(status, StatusCode::CREATED, "{starter}");
    assert_eq!(starter["version"]["version"], 5);
    assert_eq!(starter["version"]["state"], "draft");

    let rows = client
        .query(
            "SELECT user_id, session_id, acting_org, acting_role, detail FROM erweb.audit
         WHERE action='impersonated.mutation' ORDER BY detail->>'path'",
            &[],
        )
        .await
        .unwrap();
    let paths = [
        format!("{API_CONFIG}/starter"),
        format!("{API_CONFIG}/versions"),
        format!("{API_CONFIG}/versions"),
        format!("{API_CONFIG}/versions/4/publish"),
    ];
    assert_eq!(rows.len(), paths.len());
    for (row, path) in rows.iter().zip(paths) {
        assert_eq!(row.get::<_, &str>("user_id"), "staff");
        assert_eq!(row.get::<_, &str>("session_id"), "staff-session");
        assert_eq!(row.get::<_, &str>("acting_org"), "alpha");
        assert_eq!(row.get::<_, &str>("acting_role"), "admin");
        assert_eq!(
            row.get::<_, Value>("detail"),
            json!({"method":"POST","path":path})
        );
    }
}
