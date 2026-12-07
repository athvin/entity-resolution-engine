//! An `ai_review` job judges a run's grey band and decides within the
//! dataset's policy (#1613), through the real executor.
//!
//! What this pins, end to end — a real control plane, a real DuckLake whose
//! review queue a real `run_all` filled, the real `exec-task` binary in a fake
//! pod, and a local mock of the Anthropic Messages API:
//!
//!   * **AI off for the org means zero calls and zero decisions**, even with a
//!     dataset whose policy says `decide` — the acceptance's second box;
//!   * **`decide` at 0.9 resolves the confident pairs and leaves the rest**:
//!     the confident `match` is staged as a `resolve_review` under the actor
//!     `ai:<model>`, applied by the correction pass it queues, and is in the
//!     audit log with the model, its confidence and its reasoning; a
//!     low-confidence answer and a refusal stay in the queue — the
//!     acceptance's first box;
//!   * **the cap holds and the cursor resumes**: a run capped at one pair
//!     judges one and reports the rest left; the next judges the rest and
//!     never re-sends the first;
//!   * **every call is metered**, the refusal included;
//!   * **the label a decision implies is `llm`**, which training excludes;
//!   * the after-run hook queues one review per run, and none with AI off;
//!   * **undoing a decision puts the pair back in the queue** and retracts the
//!     rule it wrote, records who undid it, and the pair is never judged again.
//!
//! Its own file because it creates org `acme` and owns its database. Gated on
//! both `ER_TEST_PG_DSN` and `DEDUPE_E2E_DUCKLAKE=1`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness;

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const NICKNAMES: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");

/// The model the mock says it is — and therefore the actor's name.
const MODEL: &str = "claude-opus-5-5";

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

/// The fixture config with every scored pair made a question: `review_low`
/// down to 0.001 and `auto_merge` above any probability (1.5), so nothing
/// auto-merges and every pair the matcher scored lands in the grey band. At
/// the fixture's own thresholds (0.60 / 0.95) the corpus's scores are bimodal
/// and it raises ONE grey-band pair — and even at 0.001 only one — while the
/// policy needs several to show what it decides and what it leaves.
fn wide_band_yaml() -> String {
    assert!(
        TEST_YAML.contains("review_low: 0.60") && TEST_YAML.contains("auto_merge: 0.95"),
        "the fixture's thresholds moved; retarget this test's band"
    );
    TEST_YAML
        .replace("review_low: 0.60", "review_low: 0.001")
        .replace("auto_merge: 0.95", "auto_merge: 1.5")
}

/// The same corpus `pg_apply_corrections_dag.rs` resolves, run under the wide
/// band, so the review queue holds real grey-band pairs.
fn populate_lake(catalog: &str, data_path: &str) {
    let session = er_cli::open_lake(catalog, data_path).unwrap();
    let config = er_config::load_config_str(&wide_band_yaml()).unwrap();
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
        run_id: "01AIREVIEWDAG00000000000000",
        ingested_at: "2026-01-01 00:00:00",
        scored_at: "2026-01-02 00:00:00",
        run_at: "2026-01-03 00:00:00",
    };
    er_cli::run_all(&session, &config, &inputs).unwrap();
}

/// A local Messages API's memory: how many calls, with which keys.
#[derive(Default)]
struct Mock {
    calls: usize,
    keys: Vec<String>,
}

/// A local Messages API that answers by ARRIVAL: the first call gets a
/// confident `match` (0.95), the second a refusal, every later one a `match`
/// at 0.6 — below the policy. By arrival rather than by pair because grey-band
/// pairs in a fixture corpus routinely share a score, and the cap of one in
/// phase 2 makes the first arrival the queue's first pair.
async fn start_mock(state: Arc<Mutex<Mock>>) -> String {
    let route = axum::routing::post(
        move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
            let state = Arc::clone(&state);
            async move {
                let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(request["model"], MODEL, "the org's model, else the default");
                let mut mock = state.lock().unwrap();
                mock.calls += 1;
                mock.keys.push(
                    headers
                        .get("x-api-key")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string(),
                );
                let usage = serde_json::json!({ "input_tokens": 120, "output_tokens": 30 });
                let reply = match mock.calls {
                    2 => serde_json::json!({
                        "id": "msg_refused", "type": "message", "role": "assistant", "model": MODEL,
                        "content": [], "stop_reason": "refusal", "usage": usage,
                    }),
                    n => {
                        let confidence = if n == 1 { 0.95 } else { 0.6 };
                        serde_json::json!({
                        "id": "msg_answer", "type": "message", "role": "assistant", "model": MODEL,
                        "content": [{ "type": "text", "text": serde_json::json!({
                            "verdict": "match",
                            "confidence": confidence,
                            "reasoning": "The email addresses agree and the names differ only by a nickname.",
                        }).to_string() }],
                        "stop_reason": "end_turn", "usage": usage,
                        })
                    }
                };
                axum::Json(reply)
            }
        },
    );
    let router = axum::Router::new().route("/v1/messages", route);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

fn policy_yaml(cap: u32) -> String {
    format!(
        "{}\nreview:\n  ai:\n    mode: decide\n    min_confidence: 0.9\n    max_decisions_per_run: {cap}\n",
        wide_band_yaml()
    )
}

async fn count(client: &tokio_postgres::Client, sql: &str, dataset: &str) -> i64 {
    client.query_one(sql, &[&dataset]).await.unwrap().get(0)
}

/// The org's AI reviews waiting to run.
async fn queued_ai_reviews(client: &tokio_postgres::Client, org_id: &str) -> usize {
    pg::list_jobs(client, org_id)
        .await
        .unwrap()
        .into_iter()
        .filter(|j| j.kind == er_server::ai_review::KIND && j.state == "queued")
        .count()
}

/// The dataset's judgements with one outcome.
async fn judged(
    client: &tokio_postgres::Client,
    dataset: &str,
    outcome: &str,
) -> Vec<(String, Option<f64>, Option<String>)> {
    client
        .query(
            "SELECT review_id, confidence, resolution FROM public.ai_adjudications \
             WHERE dataset_id = $1 AND outcome = $2 ORDER BY review_id",
            &[&dataset, &outcome],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect()
}

#[tokio::test]
async fn ai_review_decides_confident_pairs_within_policy_and_never_without_the_switch() {
    let Some(db) = common::fresh_db("ai_review").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the ai_review dag e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    let tmp = std::env::temp_dir().join(format!("er_ai_review_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let config_path = tmp.join("acme.yaml").to_string_lossy().into_owned();
    std::fs::write(&config_path, policy_yaml(1)).unwrap();
    populate_lake(&catalog, &data_path);

    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    let lexicon_path = tmp.join("nickname_variants.csv");
    std::fs::write(&lexicon_path, NICKNAMES).unwrap();
    // A COPY of the TF fixture: a snapshot APPENDS to that file.
    let tf_path = tmp.join("model_test_v1.tf.csv");
    std::fs::copy(repo_fixture("model_test_v1.tf.csv"), &tf_path).unwrap();
    // The full artefact set: the correction pass the review queues resolves
    // its run context through all of it.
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
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let ds = common::default_dataset(&client, "acme").await;

    // The queue the run raised: every open grey-band pair, page by page.
    let mut pairs: Vec<String> = Vec::new();
    let mut cursor = String::new();
    loop {
        let uri = format!(
            "/v1/orgs/acme/datasets/default/reviews?reason=gray_band&status=open&limit=200{}",
            if cursor.is_empty() {
                String::new()
            } else {
                format!("&cursor={cursor}")
            }
        );
        let page = json_body(
            app.clone()
                .oneshot(op("GET", &uri, Body::empty()))
                .await
                .unwrap(),
        )
        .await;
        pairs.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["rec_a_key"].is_string() && r["rec_b_key"].is_string())
                .map(|r| r["id"].as_str().unwrap().to_string()),
        );
        match page["next_cursor"].as_str() {
            Some(next) => cursor = next.to_string(),
            None => break,
        }
    }
    assert!(
        pairs.len() >= 3,
        "the fixture corpus must raise at least three grey-band pairs: {pairs:?}"
    );
    let pair_count = i64::try_from(pairs.len()).unwrap();
    let mock_state = Arc::new(Mutex::new(Mock::default()));
    let mock_url = start_mock(Arc::clone(&mock_state)).await;
    let deployment = er_server::ai_review::Deployment::Anthropic {
        api_key: "sk-ant-deployment-test".into(),
        base_url: mock_url,
    };
    let mut harness = executor_harness::Harness::start_with_ai(&dsn, tmp.clone(), deployment).await;

    let set_ai = |enabled: bool| {
        let app = app.clone();
        async move {
            let resp = app
                .oneshot(op(
                    "PUT",
                    "/v1/orgs/acme/ai-settings",
                    Body::from(serde_json::json!({ "enabled": enabled }).to_string()),
                ))
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
        }
    };
    let judged_sql = "SELECT count(*) FROM public.ai_adjudications WHERE dataset_id = $1";

    // ---- phase 1: AI off for the org — zero calls, zero decisions ----------
    set_ai(false).await;
    harness
        .run_kind(&client, &org_id, &ds, er_server::ai_review::KIND)
        .await;
    assert_eq!(mock_state.lock().unwrap().calls, 0, "no call with AI off");
    assert_eq!(count(&client, judged_sql, &ds).await, 0);
    assert_eq!(pg::pending_count(&client, &ds).await.unwrap(), 0);
    // And the manual trigger refuses up front, saying why.
    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/acme/datasets/default/ai-review",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // The after-run hook queues nothing with AI off, and one review per run
    // with it on.
    let run = pg::enqueue(
        &client,
        &org_id,
        Some(&ds),
        "run_all_full",
        0,
        Some("hook-run"),
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    pg::mark(&client, &run.id, "succeeded").await.unwrap();
    let settled_run = pg::get_job(&client, &org_id, &run.id)
        .await
        .unwrap()
        .unwrap();
    er_server::ai_review::enqueue_after_run(&client, &settled_run).await;
    assert_eq!(
        queued_ai_reviews(&client, &org_id).await,
        0,
        "AI off: the run queues no review"
    );
    set_ai(true).await;
    er_server::ai_review::enqueue_after_run(&client, &settled_run).await;
    er_server::ai_review::enqueue_after_run(&client, &settled_run).await;
    assert_eq!(
        queued_ai_reviews(&client, &org_id).await,
        1,
        "one review per run, however often it settles"
    );
    // Switching AI off cancels it rather than letting it run and be ignored.
    set_ai(false).await;
    assert_eq!(
        queued_ai_reviews(&client, &org_id).await,
        0,
        "off cancels the queued review"
    );
    set_ai(true).await;

    // ---- phase 2: the cap — one pair per run --------------------------------
    let first = harness
        .run_kind(&client, &org_id, &ds, er_server::ai_review::KIND)
        .await;
    assert_eq!(mock_state.lock().unwrap().calls, 1, "the cap of one holds");
    assert_eq!(count(&client, judged_sql, &ds).await, 1);
    let rows = er_entities::task_instance::read::by_job(&client, &org_id, &first)
        .await
        .unwrap();
    let left = rows
        .iter()
        .find(|r| r.task_id == "adjudicate")
        .and_then(|r| r.counters.clone())
        .and_then(|c| c.get("left").and_then(serde_json::Value::as_i64));
    assert_eq!(
        left,
        Some(pair_count - 1),
        "the run says how many it left: {rows:?}"
    );
    // The queue's first pair, answered with 0.95: decided, under the model's
    // name, on the policy's 0.9.
    let decided = judged(&client, &ds, "decided").await;
    assert_eq!(decided.len(), 1, "{decided:?}");
    let decided_review = decided[0].0.clone();
    assert_eq!(decided[0].1, Some(0.95));
    assert_eq!(decided[0].2.as_deref(), Some("match"));

    // ---- phase 3: the rest, resuming from the cursor ------------------------
    std::fs::write(&config_path, policy_yaml(2_000)).unwrap();
    harness
        .run_kind(&client, &org_id, &ds, er_server::ai_review::KIND)
        .await;
    {
        let mock = mock_state.lock().unwrap();
        assert_eq!(
            mock.calls,
            pairs.len(),
            "every pair is sent exactly once across the two runs"
        );
        assert!(
            mock.keys.iter().all(|k| k == "sk-ant-deployment-test"),
            "every call carries the deployment key, handed over in the work order"
        );
    }
    assert_eq!(count(&client, judged_sql, &ds).await, pair_count);

    // What the policy did with each answer: one decided, one refusal that is
    // never a verdict, and every 0.6 left for a person.
    assert_eq!(judged(&client, &ds, "decided").await.len(), 1);
    let abstained = judged(&client, &ds, "abstained").await;
    assert_eq!(abstained.len(), 1, "{abstained:?}");
    assert_eq!(abstained[0].1, None, "a refusal carries no confidence");
    assert_eq!(abstained[0].2, None, "and resolves nothing");
    let left = judged(&client, &ds, "left").await;
    assert_eq!(left.len(), pairs.len() - 2, "{left:?}");
    assert!(
        left.iter().all(|(_, c, r)| *c == Some(0.6) && r.is_none()),
        "{left:?}"
    );
    let row = er_entities::ai_adjudication::read::by_review(&client, &org_id, &ds, &decided_review)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(row.decided_by.as_deref(), Some("ai:claude-opus-5-5"));
    assert!(row.action_id.is_some(), "the decision is a staged action");
    assert!(
        row.reasoning
            .as_deref()
            .is_some_and(|r| r.contains("email"))
    );

    // Every decision is in the audit log with actor, model and reasoning.
    let audit = client
        .query(
            "SELECT actor, detail FROM public.audit_log WHERE org = 'acme' AND action = 'ai.decide'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(audit.len(), 1, "one decision, one audit row");
    let actor: String = audit[0].get(0);
    let detail: serde_json::Value = audit[0].get(1);
    assert_eq!(actor, "ai:claude-opus-5-5");
    assert_eq!(detail["model"], MODEL);
    assert_eq!(detail["review_id"], decided_review.as_str());
    assert_eq!(detail["confidence"], 0.95);
    assert!(detail["reasoning"].as_str().is_some_and(|r| !r.is_empty()));

    // Every call metered, the refusal included.
    let metered = client
        .query(
            "SELECT sum(calls)::bigint, sum(abstentions)::bigint, sum(input_tokens)::bigint \
             FROM public.ai_usage_records WHERE dataset_id = $1",
            &[&ds],
        )
        .await
        .unwrap();
    let calls: i64 = metered[0].get(0);
    let abstentions: i64 = metered[0].get(1);
    let input_tokens: i64 = metered[0].get(2);
    assert_eq!(calls, pair_count);
    assert_eq!(abstentions, 1);
    assert_eq!(input_tokens, 120 * calls);

    // The decision is a staged steward action, applied by the pass the FIRST
    // review queued (keyed by that job). The dispatcher may already have run
    // it while phase 3's review waited behind it for the dataset's slot, so it
    // is run here only if it is still queued.
    let apply_key = format!("ai-review-apply:{first}");
    let apply = pg::list_jobs(&client, &org_id)
        .await
        .unwrap()
        .into_iter()
        .find(|j| {
            j.kind == "apply_corrections"
                && j.idempotency_key.as_deref() == Some(apply_key.as_str())
        })
        .expect("the review queued the pass that applies its decision");
    let settled = if apply.state == "queued" {
        harness.run_queued(&client, &org_id, &apply.id).await
    } else {
        apply.state.clone()
    };
    assert_eq!(settled, "succeeded");
    assert_eq!(pg::pending_count(&client, &ds).await.unwrap(), 0);
    let review_status = |id: String| {
        let app = app.clone();
        async move {
            let resp = app
                .oneshot(op(
                    "GET",
                    &format!("/v1/orgs/acme/datasets/default/reviews/{id}"),
                    Body::empty(),
                ))
                .await
                .unwrap();
            json_body(resp).await["status"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    for review in &pairs {
        let expected = if *review == decided_review {
            "resolved_match"
        } else {
            "open"
        };
        assert_eq!(review_status(review.clone()).await, expected, "{review}");
    }

    // The label the decision implies is the model's, which training excludes.
    let labels = client
        .query(
            "SELECT origin, labeled_by FROM public.pair_labels WHERE dataset_id = $1",
            &[&ds],
        )
        .await
        .unwrap();
    assert_eq!(labels.len(), 1, "one decision, one label");
    assert_eq!(labels[0].get::<_, String>(0), "llm");
    assert_eq!(labels[0].get::<_, String>(1), "ai:claude-opus-5-5");

    // ---- phase 4: nothing left — the next run sends nothing -----------------
    harness
        .run_kind(&client, &org_id, &ds, er_server::ai_review::KIND)
        .await;
    assert_eq!(
        mock_state.lock().unwrap().calls,
        pairs.len(),
        "a judged pair is never sent again, whatever came of it"
    );

    // ---- phase 5: a person undoes the decision (#1655) ----------------------
    let undo = |review: String| {
        let app = app.clone();
        async move {
            app.oneshot(op(
                "POST",
                &format!("/v1/orgs/acme/datasets/default/reviews/{review}/undo-ai"),
                Body::empty(),
            ))
            .await
            .unwrap()
        }
    };
    // Only a decision can be undone: a pair the model left is nobody's to undo.
    let left_review = judged(&client, &ds, "left").await[0].0.clone();
    assert_eq!(undo(left_review).await.status(), StatusCode::NOT_FOUND);

    let resp = undo(decided_review.clone()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let staged = json_body(resp).await;
    assert_eq!(
        staged["action_ids"].as_array().map(Vec::len),
        Some(2),
        "{staged}"
    );
    let apply_job = staged["apply_job"].as_str().unwrap().to_string();
    // Undone once: a second press is told so rather than staging it twice.
    assert_eq!(
        undo(decided_review.clone()).await.status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        harness.run_queued(&client, &org_id, &apply_job).await,
        "succeeded"
    );

    // The pair is back in the queue, and the rule the decision wrote is
    // retracted — so the reconcile that pass ran no longer forces the merge.
    assert_eq!(review_status(decided_review.clone()).await, "open");
    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            "/v1/orgs/acme/datasets/default/assertions?include_retracted=true",
            Body::empty(),
        ))
        .await
        .unwrap();
    let assertions = json_body(resp).await["items"].as_array().unwrap().clone();
    let decision_rule = row.action_id.clone().unwrap();
    let rule = assertions
        .iter()
        .find(|a| a["id"] == decision_rule.as_str() || a["assertion_id"] == decision_rule.as_str())
        .unwrap_or_else(|| panic!("the decision's assertion is listed: {assertions:?}"));
    assert_eq!(rule["active"], false, "{rule}");

    // The override is recorded on the judgement and in the audit log.
    let after =
        er_entities::ai_adjudication::read::by_review(&client, &org_id, &ds, &decided_review)
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
    assert!(
        after.overridden_by.is_some() && after.overridden_at.is_some(),
        "{after:?}"
    );
    let overrides = client
        .query(
            "SELECT detail FROM public.audit_log WHERE org = 'acme' AND action = 'ai.override'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(overrides.len(), 1);
    let detail: serde_json::Value = overrides[0].get(0);
    assert_eq!(detail["review_id"], decided_review.as_str());
    assert_eq!(detail["undid"], "match");
    assert_eq!(detail["model"], MODEL);

    // And the AI never decides that pair again.
    harness
        .run_kind(&client, &org_id, &ds, er_server::ai_review::KIND)
        .await;
    assert_eq!(
        mock_state.lock().unwrap().calls,
        pairs.len(),
        "an undone pair is not sent again"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
