//! The steward drain driven through the PRODUCTION path
//! `dispatcher::drain_and_correct` (what an `apply_corrections` job runs), rather
//! than a hand-rolled apply loop — the regression guard for the all-Rust
//! rebuild's unported `steward.drain_org`. Also exercises the `run_correct` that
//! follows the drain, so the org env carries `ER_CONFIG_PATH`.
//!
//! Its own test binary (not a second test in `pg_drain.rs`): tests within one
//! binary run on parallel threads, and this + `pg_drain` both DROP/recreate the
//! shared control-plane schema and create org `acme`, so they must not run
//! concurrently. Gated on BOTH `ER_TEST_PG_DSN` and `DEDUPE_E2E_DUCKLAKE=1`.

use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, dispatcher, pg};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness;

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
        run_id: "01DRAINRUN00000000000000000",
        ingested_at: "2026-01-01 00:00:00",
        scored_at: "2026-01-02 00:00:00",
        run_at: "2026-01-03 00:00:00",
    };
    er_cli::run_all(&session, &config, &inputs).unwrap();
}

#[tokio::test]
async fn drain_and_correct_applies_through_dispatcher() {
    let Some(db) = common::fresh_db("drain_dispatcher").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping drain-dispatcher e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    let tmp = std::env::temp_dir().join(format!("er_drain_disp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    // run_correct (which follows the drain) loads the config from ER_CONFIG_PATH.
    let config_path = tmp.join("acme.yaml").to_string_lossy().into_owned();
    std::fs::write(&config_path, TEST_YAML).unwrap();
    // The artefacts a correction pass resolves through `RunContext`. The legacy
    // arm's `run_correct` needed only the config, so this fixture was thinner
    // than any real org; a provisioned one declares all of these.
    //
    // A COPY of the TF fixture, never the fixture itself: a snapshot APPENDS to
    // it, so pointing a tenant at a committed one has the test mutate the repo.
    let lexicon_path = tmp.join("nickname_variants.csv");
    std::fs::write(&lexicon_path, NICKNAMES).unwrap();
    let tf_path = tmp.join("model_test_v1.tf.csv");
    std::fs::copy(repo_fixture("model_test_v1.tf.csv"), &tf_path).unwrap();
    populate_lake(&catalog, &data_path);

    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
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
    let create = serde_json::json!({
        "name": "acme",
        "config_path": config_path,
        "env": env,
    });
    let resp = app
        .clone()
        .oneshot(op("POST", "/v1/orgs", Body::from(create.to_string())))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            "/v1/orgs/acme/datasets/default/reviews",
            Body::empty(),
        ))
        .await
        .unwrap();
    let review_id = json_body(resp).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Subscribe to the outbound write-back (O4) BEFORE the drain. The emitter
    // checks for subscribers before opening the lake, so without this the
    // assertions below would pass for the wrong reason — nothing to deliver
    // looks exactly like nothing delivered.
    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/acme/webhooks",
            Body::from(
                r#"{"url":"https://example.test/writeback","events":["entity.write_back"]}"#,
            ),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Stage an assertion + a review resolution (stage only; drain is separate).
    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/acme/datasets/default/assertions",
            Body::from(r#"{"kind":"always","a":"crm:C001","b":"billing:B001"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            &format!("/v1/orgs/acme/datasets/default/reviews/{review_id}/resolve"),
            Body::from(r#"{"resolution":"match"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        pg::pending_count(&client, &common::default_dataset(&client, "acme").await)
            .await
            .unwrap(),
        2
    );

    // Drive the real drain path: an `apply_corrections` job, claimed and
    // planned by the executor, then run as its own task pods.
    //
    // This used to call `dispatcher::drain_and_correct` — the legacy in-process
    // arm. Every assertion below is unchanged, because they were always about
    // OUTCOMES rather than about which arm produced them, and the write-back
    // one is why this file could not be ported until now: the task path emitted
    // no `entity.write_back` at all (#770).
    let org_id = oid(&client, "acme").await;
    let ds = common::default_dataset(&client, "acme").await;
    let mut harness = executor_harness::Harness::start(&dsn, tmp.clone()).await;
    let queued = pg::enqueue(
        &client,
        &org_id,
        Some(&ds),
        "apply_corrections",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    assert!(
        dispatcher::dispatch_once(&client, Some(&mut harness.executor))
            .await
            .unwrap(),
        "the executor claims and plans the apply_corrections job"
    );
    let settled = harness
        .run_to_settlement(&client, &org_id, &queued.id)
        .await;
    assert_eq!(
        settled,
        "succeeded",
        "the apply_corrections job settled {settled:?}: {:?}",
        er_entities::task_instance::read::by_job(&client, &org_id, &queued.id)
            .await
            .unwrap()
            .iter()
            .map(|r| (r.task_id.clone(), r.state.clone(), r.error_detail.clone()))
            .collect::<Vec<_>>()
    );

    // Everything applied + marked.
    assert_eq!(
        pg::pending_count(&client, &common::default_dataset(&client, "acme").await)
            .await
            .unwrap(),
        0
    );
    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            "/v1/orgs/acme/datasets/default/assertions",
            Body::empty(),
        ))
        .await
        .unwrap();
    let rows = json_body(resp).await["items"].as_array().unwrap().clone();
    assert_eq!(rows.len(), 2, "add_assertion + match-derived assertion");
    assert!(rows.iter().all(|r| r["active"] == true));

    // The resolution survived the run_correct that followed the drain.
    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            &format!("/v1/orgs/acme/datasets/default/reviews/{review_id}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(json_body(resp).await["status"], "resolved_match");

    // ─── E10b-2: the resolution became a training label ─────────────────────
    //
    // `pair_label.origin` has declared `reviewer` as an accepted value since
    // E10b and NOTHING ever wrote one — the labels API even counted the bucket,
    // so the coverage endpoint reported a category that could not fill. A
    // steward looking at a pair and deciding is the strongest signal a model
    // can get, and it was being thrown away.
    let labels = er_entities::pair_label::read::page(
        &client,
        &common::default_dataset(&client, "acme").await,
        None,
        None,
        100,
    )
    .await
    .unwrap();
    let reviewer: Vec<_> = labels.iter().filter(|l| l.origin == "reviewer").collect();
    assert_eq!(
        reviewer.len(),
        1,
        "the match resolution leaves exactly one reviewer label, got {labels:?}"
    );
    let label = reviewer[0];
    assert_eq!(label.verdict, "match");
    // Canonical order, lower key first — the order E10b stores labels in. A
    // label on the other ordering describes a pair nothing ever scored.
    assert!(
        label.rec_a_key <= label.rec_b_key,
        "canonical pair order: {} vs {}",
        label.rec_a_key,
        label.rec_b_key
    );
    // WHO decided, carried from the staged action rather than defaulted to a
    // role — the same reason D7 forwards an end-user identity at all. Asserted
    // against the staging principal instead of a string format: this test stages
    // with the operator token, so `operator` is the right answer here, and a
    // steward resolving through the BFF would land `user:<email> via key:…`.
    // Pinning the format would make this test about the token, not the carry.
    assert_eq!(
        label.labeled_by, "operator",
        "the label must name the principal that staged the resolution"
    );
    // The `add_assertion` action is NOT a label: it is a steward asserting a
    // relationship directly, not adjudicating a pair the model proposed, and
    // there is no review verdict behind it.
    assert_eq!(
        labels.len(),
        1,
        "only the review resolution yields a label, got {labels:?}"
    );

    // ─── O4: the outbound write-back carries the MASTER, not a notification ──
    //
    // The incumbent's merge write-back is a paid add-on; here it is a
    // catalogued event through the same signed, retried, logged outbox every
    // other event uses, so a tenant that wants to apply the merge in their own
    // system gets the resulting record rather than a nudge to go fetch it.
    let deliveries = er_entities::webhook_delivery::read::page(
        &client,
        &oid(&client, "acme").await,
        None,
        None,
        100,
    )
    .await
    .unwrap();
    let write_backs: Vec<_> = deliveries
        .iter()
        .filter(|d| d.event_type == "entity.write_back")
        .collect();
    assert_eq!(
        write_backs.len(),
        1,
        "the match collapsed the pair into ONE entity, so one master changed: {:?}",
        deliveries
            .iter()
            .map(|d| (&d.event_type, &d.payload))
            .collect::<Vec<_>>()
    );
    let payload = &write_backs[0].payload;
    assert_eq!(payload["cause"], "review_resolved");
    // The job id, not a string the test chose: on the task path the run id IS
    // the job id, so only `enqueue` knows it.
    assert_eq!(payload["run_id"], queued.id);
    // The master is the assembled golden record, read AFTER the correction —
    // the whole reason this fires from the drain and not from the resolve
    // endpoint. A `given_name` present proves it is the record and not an id.
    assert!(
        payload["master"]["given_name"].is_string(),
        "the write-back must carry the assembled master: {payload}"
    );
    assert_eq!(
        payload["entity_id"], payload["master"]["id"],
        "the named entity and the delivered master must be the same thing"
    );
    // ...and the members, so a receiving system knows which of ITS records the
    // master now stands for. Both halves of the resolved pair are in it.
    let members = payload["members"].as_array().expect("members is a list");
    let keys: Vec<&str> = members
        .iter()
        .filter_map(|m| m["record_key"].as_str())
        .collect();
    assert!(
        keys.contains(&label.rec_a_key.as_str()) && keys.contains(&label.rec_b_key.as_str()),
        "the resolved pair must both be members of the master: {keys:?}"
    );
    assert_eq!(
        write_backs[0].state, "pending",
        "emit records, the drain delivers — the outbox property O3b established"
    );

    verify_browser_merge(
        &app,
        &client,
        &mut harness,
        &org_id,
        &ds,
        &catalog,
        &data_path,
    )
    .await;

    let _ = std::fs::remove_dir_all(&tmp);
}

async fn browser_merge(
    app: &axum::Router,
    org: &str,
    principal: &str,
    entity: &str,
    phase: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let request = Request::post(format!(
        "/internal/web/orgs/{org}/datasets/default/entities/{entity}/merge/{phase}"
    ))
    .header(header::AUTHORIZATION, format!("Session {principal}"))
    .header(header::CONTENT_TYPE, "application/json")
    .body(Body::from(body.to_string()))
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    (response.status(), json_body(response).await)
}

fn current_groups(catalog: &str, data_path: &str) -> std::collections::BTreeMap<String, String> {
    let session = er_cli::open_lake(catalog, data_path).unwrap();
    let mut statement = session
        .connection()
        .prepare("SELECT record_key, entity_id FROM lake.main.entity_membership")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

async fn verify_browser_merge(
    app: &axum::Router,
    client: &tokio_postgres::Client,
    harness: &mut executor_harness::Harness,
    org_id: &str,
    dataset_id: &str,
    catalog: &str,
    data_path: &str,
) {
    use serde_json::json;

    common::migrate_web_schema(client).await;
    for (user, role) in [("merge-steward", "steward"), ("merge-viewer", "viewer")] {
        client.execute(
            "INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES ($1,$1,$1,false)",
            &[&user],
        ).await.unwrap();
        client.execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",
            &[&user, &pg::hash_secret(user)],
        ).await.unwrap();
        client
            .execute(
                "INSERT INTO erweb.org_members (user_id,org,role) VALUES ($1,'acme',$2::text::erweb.org_role)",
                &[&user, &role],
            )
            .await
            .unwrap();
    }

    let before = current_groups(catalog, data_path);
    let mut seen = std::collections::BTreeSet::new();
    let candidates: Vec<_> = before
        .iter()
        .filter(|(_, id)| seen.insert(id.as_str()))
        .take(3)
        .collect();
    let [
        (source_key, source),
        (target_key, target),
        (blocked_key, blocked),
    ] = candidates.as_slice()
    else {
        panic!("fixture needs three resolved entities");
    };
    let selection = json!({ "target_id": target });
    for (org, token, expected) in [
        ("acme", "invalid", StatusCode::UNAUTHORIZED),
        ("acme", "merge-viewer", StatusCode::FORBIDDEN),
        ("other-workspace", "merge-steward", StatusCode::NOT_FOUND),
    ] {
        let (status, _) =
            browser_merge(app, org, token, source, "preview", selection.clone()).await;
        assert_eq!(status, expected);
    }
    let (status, plan) =
        browser_merge(app, "acme", "merge-steward", source, "preview", selection).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!(plan["source"]["id"], source.as_str());
    assert_eq!(plan["target"]["id"], target.as_str());
    let (status, _) = browser_merge(
        app,
        "acme",
        "merge-steward",
        source,
        "confirm",
        json!({ "target_id": target, "version": "0".repeat(64) }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(pg::pending_count(client, dataset_id).await.unwrap(), 0);

    let never = json!({ "kind": "never", "a": source_key, "b": blocked_key });
    let response = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/acme/datasets/default/assertions",
            Body::from(never.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let (status, _) = browser_merge(
        app,
        "acme",
        "merge-steward",
        source,
        "preview",
        json!({ "target_id": blocked }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a queued never-rule prevents the merge"
    );

    let confirm = json!({ "target_id": target, "version": plan["version"] });
    let (first, repeat) = tokio::join!(
        browser_merge(
            app,
            "acme",
            "merge-steward",
            source,
            "confirm",
            confirm.clone()
        ),
        browser_merge(
            app,
            "acme",
            "merge-steward",
            source,
            "confirm",
            confirm.clone()
        ),
    );
    assert_eq!(first.0, StatusCode::CREATED, "{}", first.1);
    assert_eq!(
        first, repeat,
        "a repeated confirmation recovers the first receipt"
    );
    let accepted = first.1;
    let actions = pg::pending_actions(client, dataset_id).await.unwrap();
    assert_eq!(actions.len(), 2, "one never-rule and one approved merge");
    let action_id = accepted["action_id"].as_str().unwrap();
    let assertion = actions
        .iter()
        .find(|action| action.id == action_id)
        .unwrap();
    assert_eq!(assertion.action["kind"], "always");
    assert!(assertion.created_by.contains("merge-steward"));
    let audit_count: i64 = client.query_one(
        "SELECT count(*) FROM public.audit_log WHERE action = 'steward.add_assertion' AND detail->>'action_id' = $1",
        &[&action_id],
    ).await.unwrap().get(0);
    assert_eq!(audit_count, 1);

    let job = accepted["apply_job"].as_str().unwrap();
    assert_eq!(
        harness.run_to_settlement(client, org_id, job).await,
        "succeeded"
    );
    let after = current_groups(catalog, data_path);
    let source_after = after
        .get(source_key.as_str())
        .expect("source still resolved");
    assert_eq!(
        source_after,
        after
            .get(target_key.as_str())
            .expect("target still resolved")
    );
    assert_ne!(
        source_after,
        after
            .get(blocked_key.as_str())
            .expect("blocked record still resolved")
    );
    assert_eq!(pg::pending_count(client, dataset_id).await.unwrap(), 0);
    let retry = browser_merge(app, "acme", "merge-steward", source, "confirm", confirm).await;
    assert_eq!(retry, (StatusCode::CREATED, accepted));
}
