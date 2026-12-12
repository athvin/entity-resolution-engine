//! #1731: an account workspace never scores with the person model.
//!
//! What a run scores with is decided where the pod's work order is built:
//! the dataset's ACTIVE registry models ride in the order, and with none,
//! `RunContext::resolve` falls back to the env's `ER_MODEL_PATH`. Two things
//! put the person model in front of an account dataset:
//!
//!   * provisioning merged `ER_PROVISION_ENV_JSON`, whose engine settings
//!     name ONE model, into every org and dataset whatever its type. The dev
//!     stack's names the person model;
//!   * the work order read the registry with the ORG id where the dataset id
//!     belongs, so it carried no models at all, and every run fell back to the
//!     env, even a dataset whose own account model was active.
//!
//! Each phase builds a real work order over the attempt channel and resolves
//! it the way the pod does:
//!   1. an account workspace provisioned with only the shared env has no person
//!      engine settings, so its run refuses and says what to set;
//!   2. its own active registry model is what the order carries and what
//!      scores;
//!   3. with `ER_PROVISION_ENV_JSON_ACCOUNT` set, a fresh account workspace
//!      scores with the account model from its first run;
//!   4. a person workspace still gets the shared settings (the control).
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_account_engine

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::dags::{self, JobKind};
use er_server::provision::Profile;
use er_server::runctx::{ResolveRequest, RunContext, models_from_order};
use er_server::{AppState, app, pg, taskpg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const EPOCH: &str = "epoch-1731";

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// A profile read the way the server reads it, from variables, so the test
/// states the deployment's configuration rather than a struct literal.
fn profile(root: &Path, account_env: Option<&Value>) -> Profile {
    let person_model = path_str(&fixture("model_test_v1.json"));
    let person_tf = path_str(&fixture("model_test_v1.tf.csv"));
    let shared = json!({
        "ER_DUCKDB_THREADS": "2",
        "ER_MODEL_PATH": person_model,
        "ER_TF_PATH": person_tf,
        "ER_MODEL_VERSION": "v0001",
        "ER_TF_SNAPSHOT_ID": "01JWMDTFSNAP00000000000001",
    })
    .to_string();
    let account = account_env.map(Value::to_string);
    let vars = [
        ("ER_PROVISION_MODE", Some("local".to_string())),
        ("ER_PROVISION_ROOT", Some(path_str(root))),
        (
            "ER_PROVISION_CONFIG_TEMPLATE_PERSON",
            Some(path_str(
                &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../er-cli/tests/fixtures/test.yaml"),
            )),
        ),
        (
            "ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT",
            Some(path_str(&fixture("acct_10/config.yaml"))),
        ),
        ("ER_PROVISION_ENV_JSON", Some(shared)),
        ("ER_PROVISION_ENV_JSON_ACCOUNT", account),
    ];
    Profile::from_lookup(|key| {
        vars.iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.clone())
    })
    .unwrap()
    .expect("provisioning is configured")
}

async fn post(router: &axum::Router, uri: &str, body: Value) -> (StatusCode, Value) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::AUTHORIZATION, "Bearer op-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Provision `org` as `entity_type` and settle it the way its `activate` step
/// would, so the queue holds nothing but the runs this test enqueues.
async fn provisioned(
    client: &tokio_postgres::Client,
    router: &axum::Router,
    org: &str,
    entity_type: &str,
) -> (String, String) {
    let (status, created) = post(
        router,
        "/v1/orgs",
        json!({ "name": org, "entity_type": entity_type }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let row = pg::get_org(client, org).await.unwrap().unwrap();
    client
        .execute(
            "UPDATE public.jobs SET state = 'succeeded' WHERE org_id = $1 AND kind = 'provision'",
            &[&row.id],
        )
        .await
        .unwrap();
    assert!(
        pg::set_org_state(client, org, "active", "provisioning")
            .await
            .unwrap()
    );
    client
        .execute(
            "UPDATE public.datasets SET state = 'active' WHERE org_id = $1",
            &[&row.id],
        )
        .await
        .unwrap();
    let ds = pg::get_dataset(client, &row.id, "default")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ds.entity_type, entity_type);
    (row.id, ds.id)
}

/// The pod's work order for a `run_all_full` on `dataset_id`, fetched over
/// the attempt channel exactly as the pod fetches it. The job is settled
/// afterwards, so the dataset's writer lock is free for the next phase.
async fn work_order(
    client: &mut tokio_postgres::Client,
    router: &axum::Router,
    org_id: &str,
    dataset_id: &str,
    token: &str,
) -> Value {
    let job = pg::enqueue(
        client,
        org_id,
        Some(dataset_id),
        "run_all_full",
        0,
        None,
        Some(&json!({ "skip_ingest": true })),
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let claimed = pg::claim(client, 1).await.unwrap().expect("claimable");
    assert_eq!(claimed.id, job.id, "the only queued job is this run");
    let dag = dags::dag_for(JobKind::RunAllFull);
    taskpg::plan(client, &claimed, &dag, EPOCH, Some("sha256:test"))
        .await
        .unwrap()
        .expect("plannable");
    let first = dag.nodes[0].task_id.clone();
    let attempt = taskpg::attempt_id(&job.id, &first, 1);
    er_entities::task_instance::update::mark_scheduled(
        client,
        &json!({"pins": [], "params": {}}),
        &attempt,
        0,
    )
    .await
    .unwrap();
    let launched = taskpg::claim_launch(
        client,
        EPOCH,
        Some(&format!("er-t-{}", &attempt[..20])),
        Some(&pg::hash_secret(token)),
        1,
    )
    .await
    .unwrap()
    .expect("the scheduled first task is claimable");
    assert_eq!(launched.id, attempt);
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/v1/internal/attempts/{attempt}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "the work order is served");
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let order: Value = serde_json::from_slice(&bytes).unwrap();
    client
        .batch_execute(&format!(
            "UPDATE public.task_instances SET state = 'succeeded', live = false \
               WHERE job_id = '{0}'; \
             UPDATE public.jobs SET state = 'succeeded' WHERE id = '{0}';",
            job.id
        ))
        .await
        .unwrap();
    order
}

/// What the pod would score with: the settings document, or the refusal.
fn scores_with(order: &Value) -> Result<String, String> {
    let models = models_from_order(&order["models"]);
    RunContext::resolve(&ResolveRequest {
        lake_env: &order["lake_env"],
        params: &json!({ "skip_ingest": true }),
        models: &models,
        drop_root: None,
        dataset_id: None,
        wants_deliveries: false,
    })
    .map(|ctx| ctx.settings_json)
    .map_err(|e| e.to_string())
}

#[tokio::test]
async fn an_account_workspace_never_scores_with_the_person_model() {
    let Some(db) = common::fresh_db("account_engine").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let root = std::env::temp_dir().join(format!("er_account_engine_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let person_model = std::fs::read_to_string(fixture("model_test_v1.json")).unwrap();
    let account_model = std::fs::read_to_string(fixture("acct_model_v1.json")).unwrap();

    // Which document a resolution picked, by name, so a failure says "the
    // person model" rather than printing two settings documents.
    let named = |scored: &Result<String, String>| -> String {
        match scored {
            Ok(s) if *s == person_model => "the PERSON model".to_string(),
            Ok(s) if *s == account_model => "the account model".to_string(),
            Ok(_) => "some other model".to_string(),
            Err(refusal) => format!("a refusal ({refusal})"),
        }
    };
    // Every phase records what went wrong rather than stopping at the first,
    // so one run against the old code shows each defect on its own line.
    let mut problems: Vec<String> = Vec::new();

    // --- 1. shared engine settings only: the account run refuses -----------
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone())
        .with_provision(Ok(Some(profile(&root, None)))));
    let (org_id, ds_id) = provisioned(&client, &router, "acctco", "account").await;
    let order = work_order(&mut client, &router, &org_id, &ds_id, "tok-1731-a").await;
    let scored = scores_with(&order);
    match &scored {
        Err(refusal) if refusal.contains("ER_TF_PATH") || refusal.contains("ER_MODEL_PATH") => {}
        other => problems.push(format!(
            "phase 1: an account workspace with only the shared provisioning env scored with \
             {} (its env names ER_MODEL_PATH={}); it must refuse and name what to set",
            named(other),
            order["lake_env"]["ER_MODEL_PATH"]
        )),
    }

    // --- 2. the dataset's own active model is what scores ------------------
    let model = pg::create_model_version(
        &client,
        &org_id,
        Some(&ds_id),
        pg::DEFAULT_MODEL_NAME,
        "account",
        &account_model,
        "v0001",
        None,
        &json!({ "origin": "test" }),
        "pg_account_engine",
    )
    .await
    .unwrap();
    pg::activate_model_version(&client, &ds_id, &model.id)
        .await
        .unwrap();
    let order = work_order(&mut client, &router, &org_id, &ds_id, "tok-1731-b").await;
    let carried = models_from_order(&order["models"]).len();
    if carried != 1 {
        problems.push(format!(
            "phase 2: the work order carried {carried} models; the dataset has one ACTIVE \
             account model, and an order without it falls back to the env"
        ));
    }
    // The TF snapshot still comes from a file; point this dataset at the
    // account one, which is what ER_PROVISION_ENV_JSON_ACCOUNT does below.
    let mut with_tf = order.clone();
    with_tf["lake_env"]["ER_TF_PATH"] = json!(path_str(&fixture("acct_model_v1.tf.csv")));
    let scored = scores_with(&with_tf);
    if scored.as_deref() != Ok(account_model.as_str()) {
        problems.push(format!(
            "phase 2: a dataset whose own account model is ACTIVE scored with {}",
            named(&scored)
        ));
    }

    // --- 3. per-type engine settings: the account model from the first run --
    let account_env = json!({
        "ER_MODEL_PATH": path_str(&fixture("acct_model_v1.json")),
        "ER_TF_PATH": path_str(&fixture("acct_model_v1.tf.csv")),
        "ER_MODEL_VERSION": "v0001",
        "ER_TF_SNAPSHOT_ID": "ACCTTFSNAP0000000000000001",
    });
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone())
        .with_provision(Ok(Some(profile(&root, Some(&account_env))))));
    let (org_id, ds_id) = provisioned(&client, &router, "acctco2", "account").await;
    let order = work_order(&mut client, &router, &org_id, &ds_id, "tok-1731-c").await;
    let scored = scores_with(&order);
    if scored.as_deref() != Ok(account_model.as_str()) {
        problems.push(format!(
            "phase 3: with ER_PROVISION_ENV_JSON_ACCOUNT set, a fresh account workspace \
             scored with {}",
            named(&scored)
        ));
    }
    if order["lake_env"]["ER_DUCKDB_THREADS"] != "2" {
        problems.push("phase 3: the shared non-engine settings were dropped".to_string());
    }

    // --- 4. a person workspace keeps the shared settings ---------------------
    let (org_id, ds_id) = provisioned(&client, &router, "personco", "person").await;
    let order = work_order(&mut client, &router, &org_id, &ds_id, "tok-1731-d").await;
    let scored = scores_with(&order);
    if scored.as_deref() != Ok(person_model.as_str()) {
        problems.push(format!(
            "phase 4: a person workspace scored with {}",
            named(&scored)
        ));
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let _ = std::fs::remove_dir_all(&root);
}
