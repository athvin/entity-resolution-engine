//! Result delivery (#1607) through the real executor, gated on both
//! `ER_TEST_PG_DSN` and `DEDUPE_E2E_DUCKLAKE=1`.
//!
//! A real `run_all_full` resolves base_10 in eight pods; its settle queues the
//! deliveries, and each `deliver` job runs as a real `exec-task` child process
//! against a real lake. What this pins, in order:
//!
//!   * **the routes before any run**: the journal is empty, a delivery with
//!     nothing to deliver is a 409, a viewer cannot start one, another
//!     dataset's destination is a 404, and a destination that pairs
//!     duplicates with CSV is refused when it is saved;
//!   * **the run's settle queues one delivery per `after_run` destination**,
//!     idempotently, and none for a cron destination, which owns a `deliver`
//!     schedule instead;
//!   * **every kind's artifact comes out of the run's snapshot** — golden
//!     records, lineage and entity events in every format, duplicates as
//!     Parquet — through the same writer the pod uses;
//!   * **the pod stages and the connector sends** (#1848): the pod writes
//!     every kind under the tenant's own exports area and holds no way into
//!     the customer's account; the connector's push reads what was staged and
//!     discards it afterwards;
//!   * **a destination that refuses this system fails visibly and leaves the
//!     run alone**: the role here can never be assumed (its region does not
//!     resolve), so
//!     the journal records each kind `failed` with class `access` and the
//!     role in the detail, the connection's health says so, a
//!     `results.delivery_failed` event is queued, the delivery job fails with
//!     that reason, and the run is still `succeeded`;
//!   * **a retry re-queues only what is unsent**, counting attempts, and a
//!     run whose every kind is `sent` is never delivered again;
//!   * **a cron destination fires through the scheduler** and delivers the
//!     latest run;
//!   * **a destination's schedule follows its trigger**, and goes with it.
//!
//! Its own file because it creates org `acme` and owns its database.

use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg, result_delivery};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness;

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const LEXICON: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");
/// A role this system can never assume from a test: its region does not
/// resolve, so STS is never reached — deterministic wherever the test runs,
/// and the same failure class a deployed connection has until #1662.
const ROLE: &str = "arn:aws:iam::123456789012:role/er-delivery-test";

fn repo_fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    bearer: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

async fn api_key(app: &axum::Router, org: &str, role: &str) -> String {
    let (status, body) = call(
        app,
        "POST",
        &format!("/v1/orgs/{org}/api-keys"),
        "op-secret",
        Some(json!({ "role": role })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["key"].as_str().unwrap().to_string()
}

/// The deliver jobs of a dataset, oldest first: (id, state, params).
async fn deliver_jobs(client: &tokio_postgres::Client, ds: &str) -> Vec<(String, String, Value)> {
    client
        .query(
            "SELECT id, state, params FROM public.jobs WHERE dataset_id = $1 AND kind = 'deliver' \
             ORDER BY created_at, id",
            &[&ds],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect()
}

/// One binding's journal rows: (kind, state, attempts, error_class, detail,
/// trigger, key).
async fn journal(
    client: &tokio_postgres::Client,
    binding: &str,
) -> Vec<(
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    String,
    String,
)> {
    client
        .query(
            "SELECT kind, state, attempts, error_class, error_detail, delivery_trigger, \
             object_key FROM public.result_deliveries WHERE dataset_binding_id = $1 ORDER BY kind",
            &[&binding],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| {
            (
                r.get(0),
                r.get(1),
                r.get(2),
                r.get(3),
                r.get(4),
                r.get(5),
                r.get(6),
            )
        })
        .collect()
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one tenant's whole delivery story, in order
async fn a_run_is_delivered_once_per_destination_and_a_refusal_is_visible() {
    let Some(db) = common::fresh_db("result_delivery").await else {
        return;
    };
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the result delivery e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    // The tenant: the pipeline fixture — a real lake, base_10 in the drop.
    let tmp = std::env::temp_dir().join(format!("er_result_delivery_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let drop = tmp.join("drop");
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    std::fs::create_dir_all(&drop).unwrap();
    let config_path = tmp.join("acme.yaml");
    std::fs::write(&config_path, TEST_YAML).unwrap();
    let lexicon_path = tmp.join("lexicon.csv");
    std::fs::write(&lexicon_path, LEXICON).unwrap();
    let tf_path = tmp.join("model_test_v1.tf.csv");
    std::fs::copy(repo_fixture("model_test_v1.tf.csv"), &tf_path).unwrap();
    for source in ["crm", "billing", "webforms"] {
        std::fs::copy(
            repo_fixture(&format!("base_10/base/{source}.csv")),
            drop.join(format!("{source}.csv")),
        )
        .unwrap();
    }
    let catalog = tmp.join("catalog.ducklake");
    let data = tmp.join("data");
    let env = json!({
        "ER_LAKE_CATALOG": catalog.to_string_lossy(),
        "ER_LAKE_DATA_PATH": data.to_string_lossy(),
        "ER_CONFIG_PATH": config_path.to_string_lossy(),
        "ER_LEXICON_PATH": lexicon_path.to_string_lossy(),
        "ER_MODEL_PATH": repo_fixture("model_test_v1.json").to_string_lossy(),
        "ER_TF_PATH": tf_path.to_string_lossy(),
        "ER_MODEL_VERSION": "v0001",
        "ER_TF_SNAPSHOT_ID": "01JWMDTFSNAP00000000000001",
    });
    pg::upsert_org_byo(
        &client,
        "acme",
        config_path.to_str().unwrap(),
        &env,
        drop.to_str(),
        None,
        None,
    )
    .await
    .unwrap();
    pg::converge_default_datasets(&mut client).await.unwrap();
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let ds = common::default_dataset(&client, "acme").await;
    // A second org, for the cross-tenant refusals.
    pg::upsert_org_byo(
        &client,
        "globex",
        config_path.to_str().unwrap(),
        &json!({}),
        None,
        None,
        None,
    )
    .await
    .unwrap();
    pg::converge_default_datasets(&mut client).await.unwrap();

    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    let admin = api_key(&app, "acme", "admin").await;
    let steward = api_key(&app, "acme", "steward").await;
    let viewer = api_key(&app, "acme", "viewer").await;
    let globex = api_key(&app, "globex", "admin").await;
    let base = "/v1/orgs/acme/datasets/default/bindings";

    // A binding needs a published config.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/default/config/versions",
        &admin,
        Some(json!({ "yaml": TEST_YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let version = body["version"].as_i64().unwrap();
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/orgs/acme/datasets/default/config/versions/{version}/publish"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A first publish queues a train and a rebuild. This test runs its own
    // run, so those are canceled rather than left for the harness to claim.
    for job in body["jobs_enqueued"].as_array().unwrap() {
        pg::mark(&client, job.as_str().unwrap(), "canceled")
            .await
            .unwrap();
    }

    let (status, connection) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(json!({
            "name": "results",
            "provider": "s3",
            "directions": ["egress"],
            "settings": {
                "bucket": "acme-results",
                "prefix": "er/",
                "region": "zz-nowhere-1",
                "role_arn": ROLE,
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{connection}");
    let connection_id = connection["id"].as_str().unwrap().to_string();

    // ---- refused at save: duplicates do not flatten into CSV ----
    let (status, body) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(json!({
            "connection_id": connection_id,
            "direction": "egress",
            "result_kinds": ["golden", "duplicates"],
            "format": "csv",
            "trigger": "after_run",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body["detail"].as_str().unwrap().contains("duplicates"),
        "{body}"
    );

    // Two destinations: every run, and a nightly cron.
    let (status, every_run) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(json!({
            "connection_id": connection_id,
            "direction": "egress",
            "result_kinds": ["golden", "lineage", "entity_events"],
            "format": "jsonl",
            "trigger": "after_run",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{every_run}");
    assert!(
        every_run["schedule_id"].is_null(),
        "after_run owns no schedule"
    );
    assert!(
        every_run["last_delivery"].is_null(),
        "nothing delivered yet"
    );
    let every_run_id = every_run["id"].as_str().unwrap().to_string();
    let (status, nightly) = call(
        &app,
        "POST",
        base,
        &admin,
        Some(json!({
            "connection_id": connection_id,
            "direction": "egress",
            "result_kinds": ["duplicates"],
            "format": "parquet",
            "trigger": "0 3 * * *",
            "path_template": "nightly/{date}/{run_id}.{format}",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{nightly}");
    let nightly_id = nightly["id"].as_str().unwrap().to_string();
    let nightly_schedule = nightly["schedule_id"].as_str().unwrap().to_string();
    let schedule = er_entities::schedule::read::list(&client, &ds)
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.id == nightly_schedule)
        .expect("the cron destination owns a schedule");
    assert_eq!(schedule.kind, result_delivery::KIND);
    assert_eq!(schedule.source, "binding");
    assert_eq!(schedule.cron, "0 3 * * *");
    assert_eq!(
        schedule.params,
        result_delivery::schedule_params(&nightly_id)
    );
    // Not through the generic schedules API: the destination owns it.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/default/schedules",
        &admin,
        Some(json!({ "kind": "deliver", "cron": "0 4 * * *", "params": {} })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    // ---- the routes before any run ----
    let deliveries = format!("{base}/{every_run_id}/deliveries");
    let (status, body) = call(&app, "GET", &deliveries, &viewer, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!([]));
    let (status, body) = call(&app, "POST", &deliveries, &steward, Some(json!({}))).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "nothing to deliver yet: {body}"
    );
    let (status, _) = call(&app, "POST", &deliveries, &viewer, Some(json!({}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/orgs/globex/datasets/default/bindings/{every_run_id}/deliveries"),
        &globex,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another org's destination");
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/datasets/default/bindings/{every_run_id}/deliveries"),
        &globex,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a key of another org");

    // A subscriber for the delivery events.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/orgs/acme/webhooks",
        &admin,
        Some(json!({
            "url": "https://example.test/hook",
            "events": ["results.delivered", "results.delivery_failed"],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // ---- a real run; its settle queues the after_run delivery ----
    let mut harness = executor_harness::Harness::start(&dsn, tmp.clone()).await;
    let run_id = harness
        .run_kind(&client, &org_id, &ds, "run_all_full")
        .await;
    let queued = deliver_jobs(&client, &ds).await;
    assert_eq!(queued.len(), 1, "one per after_run destination: {queued:?}");
    let (first_job, state, params) = &queued[0];
    assert_eq!(state, "queued");
    assert_eq!(
        params,
        &json!({ "binding_id": every_run_id, "run_id": run_id, "trigger": "after_run" })
    );
    // A settle seen twice queues it once.
    let settled_run = pg::get_job(&client, &org_id, &run_id)
        .await
        .unwrap()
        .unwrap();
    result_delivery::enqueue_after_run(&client, &settled_run).await;
    assert_eq!(deliver_jobs(&client, &ds).await.len(), 1);
    let run = er_entities::job::read::latest_succeeded_run(&client, &ds, None)
        .await
        .unwrap()
        .into_iter()
        .next()
        .expect("the run is the latest succeeded one");
    assert_eq!(run.id, run_id);
    let snapshot = run.snapshot.expect("finish published the run's snapshot");

    // ---- every kind's artifact comes out of the run's snapshot ----
    {
        let session = er_cli::open_lake(catalog.to_str().unwrap(), data.to_str().unwrap())
            .expect("open the lake");
        let mut counts = std::collections::BTreeMap::new();
        for (kind, format) in [
            ("golden", "jsonl"),
            ("golden", "csv"),
            ("golden", "parquet"),
            ("lineage", "jsonl"),
            ("duplicates", "parquet"),
            ("duplicates", "jsonl"),
            ("entity_events", "jsonl"),
            ("entity_events", "csv"),
            ("entity_events", "parquet"),
        ] {
            let artifact = result_delivery::write_artifact(
                &session,
                er_config::EntityType::Person,
                kind,
                format,
                snapshot,
                &run_id,
                &tmp.join(format!("artifact-{kind}.{format}")),
                3,
                er_server::exports::MAX_ROWS,
            )
            .unwrap_or_else(|f| panic!("{kind} as {format}: {f:?}"));
            let bytes = std::fs::read(&artifact.path).unwrap();
            assert_eq!(i64::try_from(bytes.len()).unwrap(), artifact.bytes);
            assert_eq!(
                result_delivery::digest(&artifact.path).unwrap().1,
                artifact.sha256
            );
            if format == "jsonl" {
                assert_eq!(
                    i64::try_from(String::from_utf8_lossy(&bytes).lines().count()).unwrap(),
                    artifact.rows,
                    "{kind}: one line per row"
                );
            }
            std::fs::remove_file(&artifact.path).unwrap();
            counts.insert(format!("{kind}.{format}"), artifact.rows);
        }
        assert_eq!(
            counts["golden.jsonl"], 10,
            "base_10 resolves to ten entities"
        );
        assert_eq!(counts["golden.csv"], 10);
        assert_eq!(counts["golden.parquet"], 10);
        assert!(
            counts["lineage.jsonl"] > counts["golden.jsonl"],
            "{counts:?}"
        );
        assert_eq!(counts["duplicates.parquet"], counts["duplicates.jsonl"]);
        assert!(
            counts["entity_events.jsonl"] >= 10,
            "every entity was created: {counts:?}"
        );
        assert_eq!(counts["entity_events.csv"], counts["entity_events.jsonl"]);
        assert_eq!(
            counts["entity_events.parquet"],
            counts["entity_events.jsonl"]
        );
        let refused_at = tmp.join("artifact-refused.csv");
        let refused = result_delivery::write_artifact(
            &session,
            er_config::EntityType::Person,
            "duplicates",
            "csv",
            snapshot,
            &run_id,
            &refused_at,
            3,
            er_server::exports::MAX_ROWS,
        )
        .unwrap_err();
        assert_eq!(refused.class, result_delivery::FailureClass::Precondition);
        assert!(!refused_at.exists(), "nothing is left behind on error");
    }

    // ---- the refused destination: visible, and the run untouched ----
    let delivered = harness.run_queued(&client, &org_id, first_job).await;
    assert_eq!(delivered, "failed", "a kind was not delivered");
    let job = pg::get_job(&client, &org_id, first_job)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.error_class.as_deref(), Some("precondition"));
    let detail = job.error_detail.clone().unwrap_or_default();
    assert!(
        detail.contains("3 of 3 result kind(s) were not delivered") && detail.contains(ROLE),
        "the job says why, naming the role: {detail}"
    );
    // #1848: the pod staged every kind under the tenant's own area and sent
    // nothing; the connector's push read the staging, was refused, and left
    // no staged artifact behind.
    let tasks: Vec<(String, Option<Value>)> = client
        .query(
            "SELECT task_id, counters FROM public.task_instances \
             WHERE job_id = $1 AND live IS TRUE ORDER BY seq",
            &[first_job],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(
        tasks.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(),
        [
            "prepare_delivery",
            "stage_delivery",
            "push_delivery",
            "settle_delivery"
        ],
        "{tasks:?}"
    );
    assert_eq!(
        tasks[1].1,
        Some(json!({ "staged": 3, "failed": 0 })),
        "the pod staged every kind: {tasks:?}"
    );
    assert_eq!(
        tasks[2].1,
        Some(json!({ "sent": 0, "failed": 3 })),
        "the connector sent none: {tasks:?}"
    );
    let exports_dir = data.parent().unwrap().join("exports");
    let leftover: Vec<String> = std::fs::read_dir(&exports_dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with("delivery-"))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        leftover.is_empty(),
        "the push discards what it read: {leftover:?}"
    );
    let rows = journal(&client, &every_run_id).await;
    assert_eq!(
        rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        ["entity_events", "golden", "lineage"]
    );
    for (kind, state, attempts, class, detail, trigger, key) in &rows {
        assert_eq!(state, "failed", "{kind}");
        assert_eq!(*attempts, 1, "{kind}");
        assert_eq!(class.as_deref(), Some("access"), "{kind}: {detail:?}");
        assert!(
            detail.as_deref().unwrap_or_default().contains(ROLE),
            "{detail:?}"
        );
        assert_eq!(trigger, "after_run");
        assert_eq!(
            key,
            &format!("er/default/{run_id}/{kind}.jsonl"),
            "rendered under the prefix"
        );
    }
    let (_, health) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/connections/{connection_id}"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(health["last_check_ok"], false, "{health}");
    assert!(
        health["last_check_detail"]
            .as_str()
            .unwrap_or_default()
            .starts_with("result delivery:"),
        "{health}"
    );
    let events: Vec<(String, Value)> = client
        .query(
            "SELECT event_type, payload FROM public.webhook_deliveries WHERE event_type LIKE 'results.%'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "results.delivery_failed");
    let payload = &events[0].1;
    assert_eq!(payload["run_id"], run_id.as_str());
    assert_eq!(payload["snapshot"], snapshot);
    assert_eq!(
        payload["failures"].as_array().unwrap().len(),
        3,
        "{payload}"
    );
    assert_eq!(payload["failures"][0]["error_class"], "access");
    assert_eq!(
        payload["links"]["deliveries"],
        format!("/v1/orgs/acme/datasets/default/bindings/{every_run_id}/deliveries")
    );
    assert_eq!(
        pg::get_job(&client, &org_id, &run_id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "succeeded",
        "a delivery never fails the run it delivers"
    );
    // The journal and the binding say so through the API.
    let (status, listed) = call(&app, "GET", &deliveries, &viewer, None).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 3);
    for item in listed {
        assert_eq!(item["state"], "failed");
        assert_eq!(item["run_id"], run_id.as_str());
        assert_eq!(item["snapshot"], snapshot);
        assert!(
            item["location"]
                .as_str()
                .unwrap()
                .starts_with(&format!("s3://acme-results/er/default/{run_id}/")),
            "{item}"
        );
        assert!(item["manifest"].is_null(), "nothing was sent");
    }
    let (_, binding) = call(
        &app,
        "GET",
        &format!("{base}/{every_run_id}"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(binding["last_delivery"]["state"], "failed", "{binding}");
    assert_eq!(binding["last_delivery"]["run_id"], run_id.as_str());
    assert_eq!(
        binding["last_delivery"]["failed"].as_array().unwrap().len(),
        3,
        "{binding}"
    );

    // ---- a retry re-queues only what is unsent, and counts it ----
    let (status, retry) = call(&app, "POST", &deliveries, &steward, Some(json!({}))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{retry}");
    assert_eq!(
        retry["run_id"],
        run_id.as_str(),
        "the latest run, pinned now"
    );
    let retry_job = retry["job_id"].as_str().unwrap().to_string();
    assert_eq!(
        harness.run_queued(&client, &org_id, &retry_job).await,
        "failed"
    );
    let rows = journal(&client, &every_run_id).await;
    assert!(rows.iter().all(|r| r.2 == 2 && r.1 == "failed"), "{rows:?}");
    assert!(
        rows.iter().all(|r| r.5 == "after_run"),
        "the trigger is what FIRST queued it"
    );
    // A kind that reached its destination is never delivered again.
    client
        .execute(
            "UPDATE public.result_deliveries SET state = 'sent', manifest_key = object_key || \
             '.manifest.json', rows = 1, bytes = 1, sha256 = 'ab', sent_at = now() \
             WHERE dataset_binding_id = $1",
            &[&every_run_id],
        )
        .await
        .unwrap();
    let (status, again) = call(
        &app,
        "POST",
        &deliveries,
        &steward,
        Some(json!({ "run_id": run_id })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{again}");
    let again_job = again["job_id"].as_str().unwrap().to_string();
    assert_eq!(
        harness.run_queued(&client, &org_id, &again_job).await,
        "succeeded",
        "every kind sent: the job does nothing"
    );
    let rows = journal(&client, &every_run_id).await;
    assert!(rows.iter().all(|r| r.1 == "sent" && r.2 == 2), "{rows:?}");
    let (_, binding) = call(
        &app,
        "GET",
        &format!("{base}/{every_run_id}"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(binding["last_delivery"]["state"], "sent", "{binding}");
    let (_, listed) = call(&app, "GET", &deliveries, &viewer, None).await;
    assert!(
        listed[0]["manifest"]
            .as_str()
            .unwrap()
            .ends_with(".manifest.json"),
        "{listed}"
    );
    // A run that is not one is refused before anything is queued.
    let (status, _) = call(
        &app,
        "POST",
        &deliveries,
        &steward,
        Some(json!({ "run_id": "not-a-run" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // ---- the cron destination fires through the scheduler ----
    let three_am = chrono::DateTime::parse_from_rfc3339("2026-12-08T03:00:20Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let fired = er_server::dispatcher::schedule_tick(&client, three_am)
        .await
        .unwrap();
    assert!(fired >= 1, "the nightly destination's schedule fired");
    let scheduled = deliver_jobs(&client, &ds)
        .await
        .into_iter()
        .find(|(_, state, params)| state == "queued" && params["binding_id"] == nightly_id.as_str())
        .expect("a deliver job for the nightly destination");
    assert_eq!(scheduled.2, result_delivery::schedule_params(&nightly_id));
    assert_eq!(
        harness.run_queued(&client, &org_id, &scheduled.0).await,
        "failed"
    );
    let rows = journal(&client, &nightly_id).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let run_date = run.finished_at.unwrap().format("%Y-%m-%d").to_string();
    assert_eq!(
        rows[0].6,
        format!("er/nightly/{run_date}/{run_id}.parquet"),
        "the RUN's date, so a retry renders the same key"
    );
    assert_eq!(rows[0].5, "schedule");

    // ---- a destination's schedule follows its trigger, and goes with it ----
    let (status, patched) = call(
        &app,
        "PATCH",
        &format!("{base}/{nightly_id}"),
        &admin,
        Some(json!({ "trigger": "after_run" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert!(patched["schedule_id"].is_null());
    let (status, patched) = call(
        &app,
        "PATCH",
        &format!("{base}/{nightly_id}"),
        &admin,
        Some(json!({ "trigger": "30 1 * * *" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    let new_schedule = patched["schedule_id"].as_str().unwrap().to_string();
    let retargeted = er_entities::schedule::read::list(&client, &ds)
        .await
        .unwrap();
    assert!(
        !retargeted.iter().any(|s| s.id == nightly_schedule),
        "the old one is gone"
    );
    let owned = retargeted.iter().find(|s| s.id == new_schedule).unwrap();
    assert_eq!(
        (owned.kind.as_str(), owned.cron.as_str()),
        ("deliver", "30 1 * * *")
    );
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{base}/{nightly_id}"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let left = er_entities::schedule::read::list(&client, &ds)
        .await
        .unwrap();
    assert!(
        !left.iter().any(|s| s.id == new_schedule),
        "removed with its destination"
    );
    let (status, _) = call(
        &app,
        "GET",
        &format!("{base}/{nightly_id}/deliveries"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a removed destination");

    let _ = std::fs::remove_dir_all(&tmp);
}
