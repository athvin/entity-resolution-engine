//! Mass-update (golden field overrides) end to end through the production path:
//! stage override/clear actions via `POST /mass-update`, drain via
//! `dispatcher::drain_and_correct`, and read the golden record back — the
//! override value lands (and a clear nulls the field). Gated on BOTH
//! `ER_TEST_PG_DSN` and `DEDUPE_E2E_DUCKLAKE=1`. Its own binary (tests in one
//! binary race on the shared control-plane schema).

use std::path::PathBuf;

use arrow::array::{Array, StringArray};
use arrow::record_batch::RecordBatch;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness;
use crate::pg_browser_datasets::{browser, call};

/// The org's id for a test org name (child wrappers key on org_id).
async fn oid(client: &tokio_postgres::Client, name: &str) -> String {
    er_server::pg::org_id_by_name(client, name)
        .await
        .expect("org lookup")
        .expect("org exists")
}

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const NICKNAMES: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");

fn repo_fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

fn op(method: &str, uri: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap()
}

async fn json_body(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn populate_lake(catalog: &str, data_path: &str) {
    let session = er_cli::open_lake(catalog, data_path).unwrap();
    let config = er_config::load_config_str(TEST_YAML).unwrap();
    let lexicon: Vec<(String, String)> = NICKNAMES
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("base_10/base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: std::path::Path::new(&tf_csv),
        model_version: "v0001",
        tf_snapshot_id: "01JWMDTFSNAP00000000000001",
    };
    let inputs = er_cli::PipelineInputs {
        mode: "full",
        rebuild_reason: None,
        segment: None,
        lexicon: &lexicon,
        ignore_words: &[],
        deliveries: &deliveries,
        model: &model,
        run_id: "01MASSUPDRUN0000000000000000",
        ingested_at: "2026-01-01 00:00:00",
        scored_at: "2026-01-02 00:00:00",
        run_at: "2026-01-03 00:00:00",
    };
    er_cli::run_all(&session, &config, &inputs).unwrap();
}

/// Read the golden-records list as Arrow IPC batches (the data lane is binary Arrow,
/// not JSON).
async fn golden_rows(app: &axum::Router) -> Vec<RecordBatch> {
    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            "/v1/orgs/acme/datasets/default/golden-records",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    arrow::ipc::reader::StreamReader::try_new(std::io::Cursor::new(bytes.to_vec()), None)
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// A Utf8 column of a batch, by name.
fn str_col<'a>(batch: &'a RecordBatch, name: &str) -> &'a StringArray {
    let idx = batch.schema().index_of(name).unwrap();
    batch
        .column(idx)
        .as_any()
        .downcast_ref::<StringArray>()
        .unwrap()
}

/// The golden `email` for an entity across the Arrow page (`None` if the field is
/// null or the entity is absent).
async fn golden_email(app: &axum::Router, entity_id: &str) -> Option<String> {
    for batch in &golden_rows(app).await {
        let ids = str_col(batch, "id");
        let emails = str_col(batch, "email");
        for i in 0..batch.num_rows() {
            if ids.value(i) == entity_id {
                return emails.is_valid(i).then(|| emails.value(i).to_string());
            }
        }
    }
    None
}

#[tokio::test]
async fn mass_update_overrides_and_clears_golden_fields() {
    let Some(db) = common::fresh_db("mass_update").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping mass-update e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    let tmp = std::env::temp_dir().join(format!("er_massupd_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let config_path = tmp.join("acme.yaml").to_string_lossy().into_owned();
    std::fs::write(&config_path, TEST_YAML).unwrap();
    // The model artefacts a correction pass resolves through `RunContext`. The
    // legacy arm's `run_correct` needed only the config, so this fixture was
    // thinner than any real org; a provisioned one declares all of these
    // (`scripts/check_kind.sh`, `scripts/frontend-dev/env.sh`).
    //
    // A COPY of the TF fixture, never the fixture itself: a snapshot APPENDS to
    // that file, so pointing a tenant at a committed one has the test mutate
    // the repo.
    let lexicon_path = tmp.join("nickname_variants.csv");
    std::fs::write(&lexicon_path, NICKNAMES).unwrap();
    let tf_path = tmp.join("model_test_v1.tf.csv");
    std::fs::copy(repo_fixture("model_test_v1.tf.csv"), &tf_path).unwrap();
    populate_lake(&catalog, &data_path);

    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let web_assets = tempfile::tempdir().unwrap();
    std::fs::write(
        web_assets.path().join("index.html"),
        "<main>Workspace</main>",
    )
    .unwrap();
    let state = AppState::with_pg("op-secret".to_string(), dsn.clone());
    let web = browser(state.clone(), web_assets.path(), false);
    let app = app(state);
    let env = serde_json::json!({
        "ER_LAKE_CATALOG": catalog,
        "ER_LAKE_DATA_PATH": data_path,
        "ER_CONFIG_PATH": config_path,
        "ER_LEXICON_PATH": lexicon_path.to_string_lossy(),
        "ER_MODEL_PATH": repo_fixture("model_test_v1.json"),
        "ER_TF_PATH": tf_path.to_string_lossy(),
        "ER_MODEL_VERSION": "v0001",
        "ER_TF_SNAPSHOT_ID": "01JWMDTFSNAP00000000000001",
    });
    let create = serde_json::json!({ "name": "acme", "config_path": config_path, "env": env });
    let resp = app
        .clone()
        .oneshot(op("POST", "/v1/orgs", Body::from(create.to_string())))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Pick an entity to edit (first row of the Arrow page).
    let batches = golden_rows(&app).await;
    let entity_id = str_col(&batches[0], "id").value(0).to_string();

    // 1) Override `email` for that entity, then drain + correct.
    let body = serde_json::json!({
        "items": [{ "entity_id": entity_id, "attribute": "email", "value": "override@dupezero.test" }]
    });
    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/acme/datasets/default/mass-update",
            Body::from(body.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        pg::pending_count(&client, &common::default_dataset(&client, "acme").await)
            .await
            .unwrap(),
        1
    );
    // A correction pass as the product runs one: an `apply_corrections` job
    // claimed and planned by the executor, then run as its own task pods. This
    // used to call the legacy in-process arm directly; the assertions are
    // unchanged, because they were always about outcomes rather than about
    // which arm produced them.
    let org_id = oid(&client, "acme").await;
    let ds = common::default_dataset(&client, "acme").await;
    let mut harness = executor_harness::Harness::start(&dsn, tmp.clone()).await;
    harness.apply_corrections(&client, &org_id, &ds).await;
    assert_eq!(
        golden_email(&app, &entity_id).await.as_deref(),
        Some("override@dupezero.test"),
        "the override value lands on the golden record"
    );

    // 2) Clear `email` through the signed Results route, then drain and correct.
    signed_clear(&web, &client, &ds, &entity_id).await;
    let edit = serde_json::json!({ "search": "", "attribute": "email", "operation": "set", "value": "bulk@dupezero.test" });
    let prior = preview_bulk(&web, &edit).await;
    harness.apply_corrections(&client, &org_id, &ds).await;
    assert_eq!(
        golden_email(&app, &entity_id).await,
        None,
        "clear_field nulls the golden field"
    );

    let prior_request = confirm_bulk_request(&edit, &prior);
    assert_eq!(
        submit_bulk(&web, prior_request).await.0,
        StatusCode::CONFLICT
    );
    let reviewed = preview_bulk(&web, &edit).await;
    let records: usize = golden_rows(&app)
        .await
        .iter()
        .map(RecordBatch::num_rows)
        .sum();
    assert_eq!(reviewed["count"], records);
    assert_eq!(reviewed["capped"], false);
    let request = confirm_bulk_request(&edit, &reviewed);
    let (status, receipt) = submit_bulk(&web, request.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt["count"], records);
    assert_eq!(
        harness
            .run_queued(&client, &org_id, receipt["apply_job"].as_str().unwrap())
            .await,
        "succeeded"
    );
    assert_eq!(
        golden_email(&app, &entity_id).await.as_deref(),
        Some("bulk@dupezero.test")
    );
    assert_eq!(submit_bulk(&web, request).await, (StatusCode::OK, receipt));
    assert_eq!(pg::pending_count(&client, &ds).await.unwrap(), 0);

    // 3) Validation: an unknown attribute is rejected.
    let bad = serde_json::json!({
        "items": [{ "entity_id": entity_id, "attribute": "not_a_field", "value": "x" }]
    });
    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/acme/datasets/default/mass-update",
            Body::from(bad.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // 4) The edits are audited.
    let resp = app
        .oneshot(op("GET", "/v1/orgs/acme/audit", Body::empty()))
        .await
        .unwrap();
    let audit = json_body(resp).await;
    assert!(
        audit
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["action"] == "steward.mass_update"),
        "mass_update is on the audit ledger"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

async fn signed_clear(
    web: &axum::Router,
    client: &tokio_postgres::Client,
    dataset_id: &str,
    entity_id: &str,
) {
    common::migrate_web_schema(client).await;
    client.batch_execute(
        "INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES ('staff','staff@example.test','Staff',true);
         CREATE FUNCTION erweb.refuse_mass_update_audit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'fixture mass update audit refusal'; END; $$;
         CREATE TRIGGER refuse_mass_update_audit BEFORE INSERT ON erweb.audit FOR EACH ROW
         WHEN (NEW.action='impersonated.mutation') EXECUTE FUNCTION erweb.refuse_mass_update_audit();",
    ).await.unwrap();
    let token = "staff-mass-update";
    client.execute(
        "INSERT INTO erweb.sessions
         (id,user_id,token_hash,expires_at,impersonating_org,impersonated_role,impersonation_expires_at)
         VALUES ('staff-session','staff',$1,now()+interval '1 hour','acme','steward',now()+interval '30 minutes');",
        &[&pg::hash_secret(token)],
    ).await.unwrap();
    let route = "/api/orgs/acme/datasets/default/mass-update";
    let origin = Some("https://example.test");
    let edit = serde_json::json!({
        "items": [{ "entity_id": entity_id, "attribute": "email", "clear": true }]
    });
    assert_eq!(
        call(web, Method::POST, route, Some(token), None, edit.clone())
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let pending = pg::pending_count(client, dataset_id).await.unwrap();
    assert_eq!(
        call(web, Method::POST, route, Some(token), origin, edit.clone())
            .await
            .0,
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(
        pg::pending_count(client, dataset_id).await.unwrap(),
        pending
    );
    client
        .batch_execute("DROP TRIGGER refuse_mass_update_audit ON erweb.audit")
        .await
        .unwrap();
    let (status, receipt) = call(web, Method::POST, route, Some(token), origin, edit).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt["action_ids"].as_array().unwrap().len(), 1);
    let audit = client
        .query_one(
            "SELECT session_id,detail FROM erweb.audit WHERE action='impersonated.mutation'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(audit.get::<_, String>(0), "staff-session");
    assert_eq!(
        audit.get::<_, serde_json::Value>(1)["path"],
        "/v1/orgs/acme/datasets/default/mass-update"
    );
}

const BULK_EDIT: &str = "/app-api/orgs/acme/datasets/default/results/field-edit";

async fn preview_bulk(web: &axum::Router, body: &serde_json::Value) -> serde_json::Value {
    let (status, plan) = call(
        web,
        Method::POST,
        &format!("{BULK_EDIT}/preview"),
        Some("staff-mass-update"),
        Some("https://example.test"),
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    plan
}

fn confirm_bulk_request(
    body: &serde_json::Value,
    preview: &serde_json::Value,
) -> serde_json::Value {
    let mut body = body.clone();
    body["version"] = preview["version"].clone();
    body
}

async fn submit_bulk(
    web: &axum::Router,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    call(
        web,
        Method::POST,
        &format!("{BULK_EDIT}/confirm"),
        Some("staff-mass-update"),
        Some("https://example.test"),
        body,
    )
    .await
}
