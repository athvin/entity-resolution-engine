//! The profile narrative and record enrichment on er-server (#1718), over real
//! Postgres, a real DuckLake populated by `er_cli::run_all` over base_10, and a
//! local mock of the Messages API. Gated on BOTH `ER_TEST_PG_DSN` and
//! `DEDUPE_E2E_DUCKLAKE=1`.
//!
//! What this pins:
//!
//! - the narrative reads the stored profile itself and the model sees only
//!   its statistics — no value from the corpus, whatever the caller's role;
//! - enrichment sends exactly one record's enrichable fields, drops what the
//!   allowlist and the current values rule out, and applies nothing;
//! - both are metered under their purposes, a refusal counted as an
//!   abstention;
//! - nothing profiled is a 409, an unknown entity a 404, AI off a 409, and
//!   the lattice holds (a viewer narrates, only a steward enriches).
//!
//! Its own file because it creates org `acme` and owns its database.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use arrow::array::{Array, StringArray};
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;
use crate::pg_browser_datasets::{browser, call as browser_call};

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const NICKNAMES: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");
const DEPLOYMENT_KEY: &str = "sk-deployment-narrative";

fn repo_fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

/// Write base_10's resolved results into a fresh DuckLake. `run_all` also
/// writes the standardized corpus's tier-1 profile the narrative reads.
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
        run_id: "01NARRATIVERUN000000000000",
        ingested_at: "2026-01-01 00:00:00",
        scored_at: "2026-01-02 00:00:00",
        run_at: "2026-01-03 00:00:00",
    };
    er_cli::run_all(&session, &config, &inputs).unwrap();
}

fn req(method: &str, uri: &str, bearer: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn call(router: &axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let resp = router.clone().oneshot(request).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// What the mock saw, and what it will answer next.
#[derive(Default)]
struct Mock {
    bodies: Vec<Value>,
    answers: VecDeque<Value>,
}

fn answered(answer: &Value) -> Value {
    json!({
        "id": "msg_test", "type": "message", "role": "assistant",
        "model": "claude-opus-5-5",
        "content": [{ "type": "text", "text": answer.to_string() }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 700, "output_tokens": 90 },
    })
}

async fn start_mock(mock: Arc<Mutex<Mock>>) -> String {
    let route = axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
        let mock = Arc::clone(&mock);
        async move {
            let mut state = mock.lock().unwrap();
            state.bodies.push(body);
            axum::Json(state.answers.pop_front().expect("an answer queued"))
        }
    });
    let router = axum::Router::new().route("/v1/messages", route);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

fn user_text(body: &Value) -> String {
    body["messages"][0]["content"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[tokio::test]
async fn the_narrative_and_enrichment_run_on_er_server_with_their_data_boundaries() {
    let Some(db) = common::fresh_db("narrative_enrich").await else {
        return;
    };
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the narrative and enrichment e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let dsn = db.dsn().to_string();
    let tmp = std::env::temp_dir().join(format!("er_narrative_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let config_path = tmp.join("config.yaml");
    std::fs::write(&config_path, TEST_YAML).unwrap();
    let config_path = config_path.to_string_lossy().into_owned();
    populate_lake(&catalog, &data_path);

    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let mock = Arc::new(Mutex::new(Mock::default()));
    let mock_url = start_mock(Arc::clone(&mock)).await;
    let assets = tempfile::tempdir().unwrap();
    std::fs::write(assets.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let state = AppState::with_pg("op-secret".to_string(), dsn.clone()).with_anthropic(Some(
        er_server::ai_review::Deployment::Anthropic {
            api_key: DEPLOYMENT_KEY.to_string(),
            base_url: mock_url,
        },
    ));
    let web = browser(state.clone(), assets.path(), false);
    let router = app(state);
    let (status, out) = call(
        &router,
        req(
            "POST",
            "/v1/orgs",
            "op-secret",
            &json!({
                "name": "acme",
                "config_path": config_path,
                "env": { "ER_LAKE_CATALOG": catalog, "ER_LAKE_DATA_PATH": data_path, "ER_CONFIG_PATH": config_path },
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{out}");
    let mint = |role: &str| {
        let router = router.clone();
        let role = role.to_string();
        async move {
            call(
                &router,
                req(
                    "POST",
                    "/v1/orgs/acme/api-keys",
                    "op-secret",
                    &json!({ "role": role }),
                ),
            )
            .await
            .1["key"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let viewer = mint("viewer").await;
    let steward = mint("steward").await;
    let admin = mint("admin").await;
    let base = "/v1/orgs/acme/datasets/default";
    let narrate = format!("{base}/profile/explain");

    // ── the narrative: statistics in, prose and drafts out ────────────────
    let (status, out) = call(
        &router,
        req(
            "POST",
            &narrate,
            &viewer,
            &json!({ "subject": "golden", "tier": 2 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "nothing profiled: {out}");
    let (status, _) = call(
        &router,
        req(
            "POST",
            &narrate,
            &viewer,
            &json!({ "subject": "everything", "tier": 1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        mock.lock().unwrap().bodies.is_empty(),
        "no call for a refusal"
    );

    mock.lock().unwrap().answers.push_back(answered(&json!({
        "narrative": "Ten entities, mostly complete.\n\nBlock on email.\nBLOCKING: email",
    })));
    let (status, out) = call(
        &router,
        req(
            "POST",
            &narrate,
            &viewer,
            &json!({ "subject": "standardized", "tier": 1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(
        out["summary"],
        "Ten entities, mostly complete.\n\nBlock on email."
    );
    assert_eq!(out["blocking"], json!(["email"]));
    {
        let seen = mock.lock().unwrap();
        let sent = user_text(&seen.bodies[0]);
        assert!(sent.contains("\"subject\":\"standardized\""), "{sent}");
        assert!(sent.contains("fill_rate"), "{sent}");
        for forbidden in [
            "top_values",
            "lex_min",
            "lex_max",
            "num_min",
            "num_max",
            "@",
        ] {
            assert!(
                !sent.contains(forbidden),
                "{forbidden} reached the model: {sent}"
            );
        }
        assert_eq!(seen.bodies[0]["output_config"]["effort"], "low");
    }

    // ── enrichment: one record's fields in, checked suggestions out ───────
    let resp = router
        .clone()
        .oneshot(req(
            "GET",
            &format!("{base}/golden-records"),
            "op-secret",
            &Value::Null,
        ))
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
        .await
        .unwrap();
    let reader =
        arrow::ipc::reader::StreamReader::try_new(std::io::Cursor::new(bytes.to_vec()), None)
            .unwrap();
    let mut entity_id = None;
    for batch in reader {
        let batch = batch.unwrap();
        let ids = batch
            .column(batch.schema().index_of("id").unwrap())
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap()
            .clone();
        if ids.len() > 0 {
            entity_id = Some(ids.value(0).to_string());
            break;
        }
    }
    let entity_id = entity_id.expect("base_10 resolves to entities");
    let enrich = format!("{base}/golden-records/{entity_id}/enrich");

    let (status, _) = call(&router, req("POST", &enrich, &viewer, &Value::Null)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "enrichment precedes a write");
    let (status, _) = call(
        &router,
        req(
            "POST",
            &format!("{base}/golden-records/nobody/enrich"),
            &steward,
            &Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    mock.lock()
        .unwrap()
        .answers
        .push_back(answered(&json!({ "suggestions": [
        { "field": "addr_unit", "value": "Suite 410", "reason": "Implied by the street." },
        { "field": "entity_id", "value": "e-2", "reason": "Not enrichable." },
        { "field": "addr_unit", "value": "Suite 9", "reason": "A second one." },
    ] })));
    let (status, out) = call(&router, req("POST", &enrich, &steward, &Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["refused"], false);
    assert_eq!(
        out["suggestions"],
        json!([{ "field": "addr_unit", "value": "Suite 410", "reason": "Implied by the street." }])
    );
    {
        let seen = mock.lock().unwrap();
        let sent = user_text(&seen.bodies[1]);
        assert!(sent.starts_with("Current golden record"), "{sent}");
        assert!(sent.contains("\"given_name\""), "{sent}");
        assert!(
            !sent.contains(&entity_id),
            "nothing outside the allowlist: {sent}"
        );
        assert!(
            !sent.contains("cluster"),
            "nothing outside the allowlist: {sent}"
        );
    }

    // A refusal is an empty, refused result — never an error.
    mock.lock().unwrap().answers.push_back(json!({
        "id": "msg_refused", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": [], "stop_reason": "refusal", "stop_details": null,
        "usage": { "input_tokens": 50, "output_tokens": 0 },
    }));
    let (status, out) = call(&router, req("POST", &enrich, &steward, &Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["refused"], true);
    assert_eq!(out["suggestions"], json!([]));

    verify_signed_enrichment(&web, &client, &mock, &entity_id).await;

    // ── one meter ──────────────────────────────────────────────────────────
    let rows = client
        .query(
            "SELECT purpose, CAST(sum(calls) AS BIGINT), CAST(sum(abstentions) AS BIGINT) \
             FROM public.ai_usage_records GROUP BY purpose ORDER BY purpose",
            &[],
        )
        .await
        .unwrap();
    let metered: Vec<(String, i64, i64)> = rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        metered,
        vec![
            ("enrich".to_string(), 3, 1),
            ("profile_narrative".to_string(), 1, 0),
        ]
    );

    // ── AI off: documented, and nothing asked ──────────────────────────────
    let (status, _) = call(
        &router,
        req(
            "PUT",
            "/v1/orgs/acme/ai-settings",
            &admin,
            &json!({ "enabled": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let calls_before = mock.lock().unwrap().bodies.len();
    let (status, out) = call(
        &router,
        req(
            "POST",
            &narrate,
            &viewer,
            &json!({ "subject": "standardized", "tier": 1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    let (status, _) = call(&router, req("POST", &enrich, &steward, &Value::Null)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, out) =
        signed_enrich(&web, "steward", Some("https://example.test"), &entity_id).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{out}");
    assert_eq!(out["code"], "internal");
    assert_eq!(mock.lock().unwrap().bodies.len(), calls_before);
    let _ = std::fs::remove_dir_all(&tmp);
}

async fn signed_enrich(
    web: &axum::Router,
    actor: &str,
    origin: Option<&str>,
    entity_id: &str,
) -> (StatusCode, Value) {
    browser_call(
        web,
        axum::http::Method::POST,
        "/api/orgs/acme/datasets/default/enrich",
        Some(actor),
        origin,
        json!({"entity_id":entity_id}),
    )
    .await
}

async fn verify_signed_enrichment(
    web: &axum::Router,
    client: &tokio_postgres::Client,
    mock: &Mutex<Mock>,
    entity_id: &str,
) {
    common::migrate_web_schema(client).await;
    client
        .batch_execute(
            "INSERT INTO erweb.users (id,email,display_name) VALUES
         ('viewer','viewer@example.test','Viewer'),('steward','steward@example.test','Steward');
         INSERT INTO erweb.org_members (user_id,org,role) VALUES
         ('viewer','acme','viewer'),('steward','acme','steward');",
        )
        .await
        .unwrap();
    for actor in ["viewer", "steward"] {
        client
            .execute(
                "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at)
             VALUES ($1,$1,$2,now()+interval '1 hour')",
                &[&actor, &pg::hash_secret(actor)],
            )
            .await
            .unwrap();
    }
    let origin = Some("https://example.test");
    let calls = mock.lock().unwrap().bodies.len();
    assert_eq!(
        signed_enrich(web, "viewer", origin, entity_id).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        signed_enrich(web, "steward", None, entity_id).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        signed_enrich(web, "steward", origin, "missing").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(mock.lock().unwrap().bodies.len(), calls);

    let suggestion =
        json!({"field":"addr_unit","value":"Suite 410","reason":"Implied by the street."});
    mock.lock()
        .unwrap()
        .answers
        .push_back(answered(&json!({"suggestions":[suggestion]})));
    let ds = common::default_dataset(client, "acme").await;
    let pending = pg::pending_count(client, &ds).await.unwrap();
    let (status, out) = signed_enrich(web, "steward", origin, entity_id).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out, json!({"suggestions":[suggestion],"refused":false}));
    assert_eq!(mock.lock().unwrap().bodies.len(), calls + 1);
    assert_eq!(pg::pending_count(client, &ds).await.unwrap(), pending);
}
