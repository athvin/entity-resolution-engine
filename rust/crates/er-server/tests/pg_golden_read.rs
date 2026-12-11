//! The golden-records read API over a real per-org DuckLake (gated on BOTH
//! `ER_TEST_PG_DSN` and `DEDUPE_E2E_DUCKLAKE=1`): an org whose stored env points
//! at a lake, populated by `er_cli::run_all` over base_10, read back through
//! `GET /v1/orgs/{org}/datasets/default/golden-records` — list, keyset paging, contains-search,
//! and the malformed-cursor 422. Run with e.g.
//!   ER_TEST_PG_DSN='...' DEDUPE_E2E_DUCKLAKE=1 \
//!     cargo test -p er-server --test pg_golden_read

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use arrow::array::{Array, StringArray};
use arrow::datatypes::SchemaRef;
use arrow::record_batch::RecordBatch;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use er_server::{AppState, app, customer_api, pg};
use tower::ServiceExt;

use crate::common;
use crate::pg_browser_datasets::{browser, call};

/// A decoded golden-records Arrow page: the IPC schema, the batches, and the
/// snapshot / next-cursor that travel in response headers.
struct ArrowPage {
    schema: SchemaRef,
    batches: Vec<RecordBatch>,
    snapshot: Option<i64>,
    next_cursor: Option<String>,
}

impl ArrowPage {
    fn total_rows(&self) -> usize {
        self.batches.iter().map(RecordBatch::num_rows).sum()
    }

    fn has_field(&self, name: &str) -> bool {
        self.schema.fields().iter().any(|f| f.name() == name)
    }

    /// The non-null values of a Utf8 column across all batches, in order.
    fn string_values(&self, col: &str) -> Vec<String> {
        let mut out = Vec::new();
        for batch in &self.batches {
            let Ok(idx) = batch.schema().index_of(col) else {
                continue;
            };
            if let Some(arr) = batch.column(idx).as_any().downcast_ref::<StringArray>() {
                for i in 0..arr.len() {
                    if arr.is_valid(i) {
                        out.push(arr.value(i).to_string());
                    }
                }
            }
        }
        out
    }
}

/// Decode an `application/vnd.apache.arrow.stream` response: the headers carry the
/// snapshot and the next cursor; the body is an Arrow IPC stream.
async fn arrow_page(resp: axum::response::Response) -> ArrowPage {
    let ct = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(
        ct.starts_with("application/vnd.apache.arrow.stream"),
        "golden-records is an Arrow stream, got {ct}"
    );
    let snapshot = resp
        .headers()
        .get("x-er-snapshot")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<i64>().ok());
    let next_cursor = resp
        .headers()
        .get("x-er-next-cursor")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let reader =
        arrow::ipc::reader::StreamReader::try_new(std::io::Cursor::new(bytes.to_vec()), None)
            .unwrap();
    let schema = reader.schema();
    let batches: Vec<RecordBatch> = reader.map(Result::unwrap).collect();
    ArrowPage {
        schema,
        batches,
        snapshot,
        next_cursor,
    }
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

fn op_get(uri: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
        .body(Body::empty())
        .unwrap()
}

async fn json_body(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Write base_10's resolved results into a fresh DuckLake at `(catalog, data)`.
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
        run_id: "01READRUN000000000000000000",
        ingested_at: "2026-01-01 00:00:00",
        scored_at: "2026-01-02 00:00:00",
        run_at: "2026-01-03 00:00:00",
    };
    er_cli::run_all(&session, &config, &inputs).unwrap();
    // Session dropped here: the writer releases the catalog before the read API
    // attaches it read-only.
}

const RESULTS_PATH: &str = "/orgs/acme/datasets/default";

async fn result_request(router: &Router, path: &str, credential: Option<(&str, &str)>) -> Response {
    let mut request = Request::get(path);
    if let Some((header, value)) = credential {
        request = request.header(header, value);
    }
    router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn browser_result_reads(
    state: AppState,
    client: &tokio_postgres::Client,
    root: &Path,
    entity: &str,
    key: &str,
    snapshot: i64,
) {
    common::migrate_web_schema(client).await;
    client.batch_execute(
        "INSERT INTO erweb.users (id,email,display_name) VALUES ('reader','reader@example.test','Reader');
         INSERT INTO erweb.org_members (user_id,org,role) VALUES ('reader','acme','viewer');",
    )
    .await
    .unwrap();
    client.execute(
        "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ('reader','reader',$1,now()+interval '1 hour')",
        &[&pg::hash_secret("golden-browser-reader")],
    ).await.unwrap();
    let org_id = pg::org_id_by_name(client, "acme").await.unwrap().unwrap();
    let (_, viewer_key) = pg::issue_key(client, &org_id, "viewer").await.unwrap();
    let bearer = format!("Bearer {viewer_key}");
    let signed = Some(("cookie", "er_session=golden-browser-reader"));
    let customer = Some(("authorization", bearer.as_str()));
    std::fs::write(root.join("index.html"), "<main>Workspace</main>").unwrap();
    let web = browser(state.clone(), root, false);
    let api = customer_api::app(state);

    let keys =
        serde_urlencoded::to_string([("key", key), ("key", "missing"), ("key", key)]).unwrap();
    let cases = [
        (
            "/golden-records?limit=3&limit=1&snapshot=ignored".into(),
            "/golden-records?limit=3".into(),
        ),
        (
            format!("/golden-records/{entity}?snapshot={snapshot}.0&snapshot=ignored"),
            format!("/golden-records/{entity}?snapshot={snapshot}"),
        ),
        (
            "/duplicates?min_members=2&min_members=123&snapshot=ignored".into(),
            "/duplicates?min_members=2".into(),
        ),
        (
            format!("/distributions?snapshot={snapshot}.0"),
            format!("/distributions?snapshot={snapshot}"),
        ),
        (
            "/match-scores?band_low=0.5&band_low=0.99&limit=3".into(),
            "/match-scores?band_low=0.5&limit=3".into(),
        ),
        (format!("/records?{keys}"), format!("/records?{keys}")),
        (
            format!("/entities/{entity}/links"),
            format!("/entities/{entity}/links"),
        ),
    ];
    let mut cursor = None;
    for (browser_query, customer_query) in cases {
        let path = format!("/api{RESULTS_PATH}{browser_query}");
        let response = result_request(&web, &path, signed).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let expected = result_request(
            &api,
            &format!("/v1{RESULTS_PATH}{customer_query}"),
            customer,
        )
        .await;
        assert_eq!(expected.status(), StatusCode::OK);
        for name in ["content-type", "x-er-snapshot", "x-er-next-cursor"] {
            assert_eq!(
                response.headers().get(name),
                expected.headers().get(name),
                "{path} {name}"
            );
        }
        if let Some(value) = response.headers().get("x-er-next-cursor") {
            cursor = Some(value.to_str().unwrap().to_owned());
        }
        assert_eq!(
            to_bytes(response.into_body(), 1 << 20).await.unwrap(),
            to_bytes(expected.into_body(), 1 << 20).await.unwrap(),
            "{path}"
        );
        let unsigned = result_request(&web, &path, None).await;
        assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED, "{path}");
        let foreign = result_request(&web, &path.replacen("/acme/", "/other/", 1), signed).await;
        assert_eq!(foreign.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let next = format!("/golden-records?limit=3&cursor={}", cursor.unwrap());
    let response = result_request(&web, &format!("/api{RESULTS_PATH}{next}"), signed).await;
    let expected = result_request(&api, &format!("/v1{RESULTS_PATH}{next}"), customer).await;
    let actual_page = arrow_page(response).await;
    let expected_page = arrow_page(expected).await;
    assert_eq!(
        actual_page.string_values("id"),
        expected_page.string_values("id")
    );
    assert_eq!(actual_page.snapshot, Some(snapshot));

    let details = format!("/acme/default/records/{entity}");
    let member = serde_urlencoded::to_string([("member", key)]).unwrap();
    let duplicate_document = format!("/acme/default/duplicates?{member}");
    for path in [
        "/acme/default/records",
        details.as_str(),
        duplicate_document.as_str(),
    ] {
        let response = result_request(&web, path, signed).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap(),
            "<main>Workspace</main>"
        );
        let response = result_request(&web, path, None).await;
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
        let expected = serde_urlencoded::to_string([("next", path)]).unwrap();
        assert_eq!(
            response.headers()[header::LOCATION].to_str().unwrap(),
            format!("/login?{expected}")
        );
    }
    let preview_path = format!("/api{RESULTS_PATH}/match-preview");
    assert_eq!(
        result_request(&web, &preview_path, signed).await.status(),
        StatusCode::FORBIDDEN
    );

    for path in [
        format!("/golden-records/{entity}?snapshot=invalid"),
        "/golden-records?cursor=invalid".into(),
        "/duplicates?min_members=4&max_members=2".into(),
        "/merge-plans?format=invalid".into(),
    ] {
        let response = result_request(&web, &format!("/api{RESULTS_PATH}{path}"), signed).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path}"
        );
        assert_eq!(json_body(response).await["code"], "validation");
    }

    let other = actual_page
        .string_values("id")
        .into_iter()
        .find(|candidate| candidate != entity)
        .unwrap();
    browser_link_commands(&web, client, entity, &other).await;
}

async fn browser_link_commands(
    web: &Router,
    client: &tokio_postgres::Client,
    entity: &str,
    other: &str,
) {
    use serde_json::{Value, json};
    let origin = Some("https://example.test");
    client
        .batch_execute(
            "INSERT INTO erweb.users (id,email,display_name,is_super_admin)
            VALUES ('link-staff','links@example.test','Staff',true);",
        )
        .await
        .unwrap();
    client.execute(
        "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at,impersonating_org,
            impersonated_role,impersonation_expires_at)
         VALUES ('link-staff','link-staff',$1,now()+interval '1 hour','acme','steward',now()+interval '30 minutes')",
        &[&pg::hash_secret("link-staff-cookie")],
    ).await.unwrap();
    let actor = Some("link-staff-cookie");
    let path = format!("/api{RESULTS_PATH}/entity-links");
    let body = json!({"parent_entity_id":entity, "child_entity_id":other,"kind":"related"});
    for (cookie, request_origin) in [(Some("golden-browser-reader"), origin), (actor, None)] {
        let (status, _) = call(
            web,
            Method::POST,
            &path,
            cookie,
            request_origin,
            body.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let (status, written) = call(web, Method::POST, &path, actor, origin, body).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(written["created_by"], "user:links@example.test");
    let link_id = written["id"].as_str().unwrap();
    let route = format!("{path}/{link_id}");
    let (status, _) = call(web, Method::DELETE, &route, actor, origin, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(web, Method::DELETE, &route, actor, origin, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let audit: Value = client
        .query_one(
            "SELECT jsonb_agg(detail ORDER BY detail->>'method') FROM erweb.audit
         WHERE session_id='link-staff' AND action='impersonated.mutation'
           AND acting_org='acme' AND acting_role='steward'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        audit,
        json!([
            {"method":"DELETE", "path":format!("/v1{RESULTS_PATH}/entity-links/{link_id}")},
            {"method":"POST", "path":format!("/v1{RESULTS_PATH}/entity-links")}
        ])
    );
}

#[tokio::test]
async fn golden_records_read_over_ducklake() {
    let Some(db) = common::fresh_db("golden_read").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping golden-read e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    // A fresh lake, populated with base_10's 10 resolved entities.
    let tmp = std::env::temp_dir().join(format!("er_read_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    // The org's config on disk, so the read API can resolve the auto-merge
    // threshold for the run ledger's per-run auto-merge count (PR 1.5b).
    let config_path = tmp.join("config.yaml");
    std::fs::write(&config_path, TEST_YAML).unwrap();
    let config_path = config_path.to_string_lossy().into_owned();
    populate_lake(&catalog, &data_path);

    // An org whose env points the read API at that lake.
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let state = AppState::with_pg("op-secret".to_string(), dsn);
    let app = app(state.clone());

    // `config_path` and `env.ER_CONFIG_PATH` must name the SAME file. This
    // fixture used to send a hardcoded `/configs/acme.yaml` for the column while
    // pointing env at the real temp config it had just written — the exact
    // misconfiguration `create_org` now refuses, and one that only went unnoticed
    // here because this test never publishes: had it published, the YAML would
    // have been written to `/configs/acme.yaml` and every run would have gone on
    // reading the temp file.
    let create = serde_json::json!({
        "name": "acme",
        "config_path": config_path,
        "env": { "ER_LAKE_CATALOG": catalog, "ER_LAKE_DATA_PATH": data_path, "ER_CONFIG_PATH": config_path },
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/orgs")
                .header(header::AUTHORIZATION, "Bearer op-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(create.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Full list: all 10 entities as an Arrow stream, a pinned snapshot header, no
    // next-cursor header.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/golden-records"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let page = arrow_page(resp).await;
    assert_eq!(
        page.total_rows(),
        10,
        "base_10 resolves to 10 golden records"
    );
    let snapshot = page.snapshot.unwrap();
    assert!(snapshot >= 1);
    assert!(page.next_cursor.is_none());
    assert!(page.has_field("id"));
    assert!(page.has_field("given_name"));
    let some_entity = page
        .string_values("id")
        .into_iter()
        .next()
        .expect("at least one entity_id");

    // Keyset paging: limit=4 walks all 10 in 3 pages with no dup/missing. The next
    // cursor rides the x-er-next-cursor header.
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut uri = "/v1/orgs/acme/datasets/default/golden-records?limit=4".to_string();
    let mut pages = 0;
    loop {
        let resp = app.clone().oneshot(op_get(&uri)).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let page = arrow_page(resp).await;
        for id in page.string_values("id") {
            assert!(seen.insert(id), "entity_id must not repeat across pages");
        }
        pages += 1;
        match page.next_cursor {
            Some(c) => {
                uri = format!("/v1/orgs/acme/datasets/default/golden-records?limit=4&cursor={c}");
            }
            None => break,
        }
        assert!(pages < 10, "paging must terminate");
    }
    assert_eq!(seen.len(), 10, "paging covered every entity");
    assert_eq!(pages, 3, "10 records at limit 4 => 3 pages");

    // Contains-search: a term in no name yields an empty page (schema, no rows).
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/golden-records?q=zzzznotarealname",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(arrow_page(resp).await.total_rows(), 0);

    // A malformed cursor is a 422.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/golden-records?cursor=%%%not-base64%%%",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Detail: golden + members + lineage + events for a real entity.
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/golden-records/{some_entity}"
        )))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let detail = json_body(resp).await;
    assert_eq!(detail["golden"]["id"], some_entity);
    assert!(
        !detail["members"].as_array().unwrap().is_empty(),
        "an entity has >=1 member"
    );
    assert!(detail["lineage"].is_array());
    assert!(detail["events"].is_array());
    let some_key = detail["members"][0]["record_key"]
        .as_str()
        .unwrap()
        .to_string();

    browser_result_reads(state, &client, &tmp, &some_entity, &some_key, snapshot).await;

    // Detail of an absent entity is a 404.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/golden-records/no-such-entity",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Metrics: base_10 => 10 entities, 23 current std records, some dup groups.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/metrics"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let m = json_body(resp).await;
    assert_eq!(m["entities"], 10);
    assert_eq!(m["records"], 23);
    assert!(m["duplicate_groups"].as_i64().unwrap() >= 1);
    // run_all populates review_queue, so the gray-band pair is an open review.
    assert!(m["open_reviews"].as_i64().unwrap() >= 1);
    assert!(m["snapshot"].as_i64().unwrap() >= 1);

    // Data quality (read-only): base_10 scores over the same lake. 23 records,
    // 10 entities; every rate + the composite score in [0,1]; base_10 has dupes.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/data-quality"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let dq = json_body(resp).await;
    assert_eq!(dq["records"], 23);
    assert_eq!(dq["entities"], 10);
    assert_eq!(dq["stale_days"], 365);
    let score = dq["dq_score"].as_f64().unwrap();
    assert!((0.0..=1.0).contains(&score), "dq_score in [0,1]");
    let comp = dq["completeness"]["overall"].as_f64().unwrap();
    assert!((0.0..=1.0).contains(&comp), "completeness in [0,1]");
    assert!(
        dq["completeness"]["by_attribute"]["given_name"].is_number(),
        "per-attribute completeness present"
    );
    let dup = dq["duplicate_rate"].as_f64().unwrap();
    assert!(
        dup > 0.0 && dup <= 1.0,
        "base_10 has a nonzero duplicate rate"
    );
    assert!(dq["junk_rate"].is_number() && dq["stale_rate"].is_number());
    // The stale_days query param is honoured (presentation parameter, not config).
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/data-quality?stale_days=1",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["stale_days"], 1);
    // READ-ONLY: data-quality committed nothing — the metrics snapshot is unchanged.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/metrics"))
        .await
        .unwrap();
    assert_eq!(
        json_body(resp).await["snapshot"],
        m["snapshot"],
        "data-quality must not commit a new snapshot"
    );

    // Duplicates: groups with >=2 members, each carrying its member list.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/duplicates"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let dups = json_body(resp).await;
    let groups = dups["items"].as_array().unwrap();
    assert!(!groups.is_empty(), "base_10 has duplicate groups");
    assert!(groups[0]["member_count"].as_i64().unwrap() >= 2);
    assert!(groups[0]["members"].as_array().unwrap().len() >= 2);
    // Every group carries its confidence: the master-included average of the
    // members' attachments, the data-derived master, and the per-member map.
    // base_10's groups formed from scored edges, so none may read null.
    for g in groups {
        let members: Vec<&str> = g["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.as_str().unwrap())
            .collect();
        let master = g["master_record_key"]
            .as_str()
            .unwrap_or_else(|| panic!("group names its master: {g:?}"));
        assert!(members.contains(&master), "the master is a member: {g:?}");
        let confs = g["member_confidences"]
            .as_object()
            .unwrap_or_else(|| panic!("group carries per-member confidences: {g:?}"));
        // The average includes the master: the group's confidence is the
        // (floored) mean over EVERY member, never the non-master mean.
        let sum: i64 = members
            .iter()
            .map(|m| {
                confs[*m]
                    .as_i64()
                    .unwrap_or_else(|| panic!("every member has an attachment: {g:?}"))
            })
            .sum();
        let mean = sum as f64 / members.len() as f64;
        let got = g["group_confidence"]
            .as_i64()
            .unwrap_or_else(|| panic!("group carries its confidence: {g:?}"))
            as f64;
        assert!(
            (got - mean).abs() <= 1.0,
            "group_confidence is the floored master-included mean ({mean}), got {got}"
        );
    }

    // O6: `min_members` raises the floor. The clusters an over-merge hides in
    // are the LARGE ones, and a page ordered by entity id will not surface them.
    let biggest = groups
        .iter()
        .filter_map(|g| g["member_count"].as_i64())
        .max()
        .expect("at least one group");
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/duplicates?min_members={biggest}"
        )))
        .await
        .unwrap();
    let narrowed = json_body(resp).await;
    let narrowed_groups = narrowed["items"].as_array().unwrap();
    assert!(
        !narrowed_groups.is_empty() && narrowed_groups.len() <= groups.len(),
        "the floor must narrow, not empty, the page"
    );
    assert!(
        narrowed_groups
            .iter()
            .all(|g| g["member_count"].as_i64().unwrap() >= biggest),
        "every group must meet the floor: {narrowed_groups:?}"
    );
    // Floored at 2 regardless of what is asked — a one-member entity is not a
    // duplicate group, so admitting one would change what the endpoint means.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/duplicates?min_members=1",
        ))
        .await
        .unwrap();
    let floored = json_body(resp).await;
    assert!(
        floored["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["member_count"].as_i64().unwrap() >= 2),
        "min_members=1 must not admit single-record entities"
    );

    // ---- the group filter bar (#801): every dimension server-side ---------

    // The evidence metadata rides on every group: matched-on fields, the
    // models that scored the group's edges, and the verification flag.
    for g in groups {
        assert!(
            g["matched_fields"]
                .as_array()
                .is_some_and(|f| !f.is_empty()),
            "base_10's groups formed from scored edges, so each names its fields: {g:?}"
        );
        assert!(
            g["model_versions"]
                .as_array()
                .is_some_and(|v| v.iter().any(|m| m == "v0001")),
            "every edge was scored by model v0001: {g:?}"
        );
        assert_eq!(
            g["verified"], false,
            "nothing is asserted in this fixture, so no group is verified"
        );
    }

    // Member-record search: any member key returns its whole group.
    let first_entity = groups[0]["entity_id"].as_str().unwrap();
    let first_member = groups[0]["members"][0].as_str().unwrap();
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/duplicates?member={first_member}"
        )))
        .await
        .unwrap();
    let found = json_body(resp).await;
    let found_items = found["items"].as_array().unwrap();
    assert_eq!(
        found_items.len(),
        1,
        "a member key resolves to exactly one group"
    );
    assert_eq!(found_items[0]["entity_id"], first_entity);
    // An unknown key is an empty result, not an error.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/duplicates?member=crm:NO_SUCH_RECORD",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["items"].as_array().unwrap().len(), 0);

    // Size ceiling: the pairs bucket.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/duplicates?max_members=2",
        ))
        .await
        .unwrap();
    let pairs = json_body(resp).await;
    assert!(
        pairs["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["member_count"].as_i64().unwrap() <= 2),
        "every group under the ceiling: {pairs:?}"
    );

    // Confidence range on the display scale. The floored max must keep the top
    // group; one past it must empty the list.
    let top_conf = groups
        .iter()
        .filter_map(|g| g["group_confidence"].as_i64())
        .max()
        .expect("a group with evidence");
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/duplicates?min_confidence={top_conf}"
        )))
        .await
        .unwrap();
    let ranged = json_body(resp).await;
    let ranged_items = ranged["items"].as_array().unwrap();
    assert!(
        !ranged_items.is_empty()
            && ranged_items
                .iter()
                .all(|g| g["group_confidence"].as_i64().unwrap() >= top_conf),
        "the floor keeps the top group and narrows: {ranged:?}"
    );
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/duplicates?min_confidence={}",
            top_conf + 1
        )))
        .await
        .unwrap();
    assert_eq!(
        json_body(resp).await["items"].as_array().unwrap().len(),
        0,
        "one past the floored top matches nothing"
    );

    // Matched-by model / matched-on field, each with a negative control.
    let a_field = groups[0]["matched_fields"][0].as_str().unwrap().to_string();
    for (query, expect_some) in [
        ("matched_by=v0001", true),
        ("matched_by=v9999", false),
        (format!("matched_on={a_field}").as_str(), true),
        ("matched_on=not_a_comparison", false),
        ("verified=false", true),
        ("verified=true", false),
    ] {
        let resp = app
            .clone()
            .oneshot(op_get(&format!(
                "/v1/orgs/acme/datasets/default/duplicates?{query}"
            )))
            .await
            .unwrap();
        let body = json_body(resp).await;
        let items = body["items"].as_array().unwrap();
        assert_eq!(
            !items.is_empty(),
            expect_some,
            "{query} should {} groups",
            if expect_some { "keep" } else { "empty" }
        );
    }

    // A filter survives paging: one group per page, following the cursor, and
    // no group repeats.
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut cursor = String::new();
    loop {
        let sep = if cursor.is_empty() { "" } else { "&" };
        let resp = app
            .clone()
            .oneshot(op_get(&format!(
                "/v1/orgs/acme/datasets/default/duplicates?limit=1&matched_by=v0001{sep}{cursor}"
            )))
            .await
            .unwrap();
        let body = json_body(resp).await;
        for item in body["items"].as_array().unwrap() {
            let id = item["entity_id"].as_str().unwrap().to_string();
            assert!(
                seen.insert(id.clone()),
                "no group repeats across pages: {id}"
            );
        }
        match body["next_cursor"].as_str() {
            Some(next) => cursor = format!("cursor={next}"),
            None => break,
        }
    }
    assert_eq!(seen.len(), groups.len(), "the filter pages the whole list");

    // Tags include/exclude: name a tag, apply it to one group, and the list
    // narrows to (or past) exactly that group.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/orgs/acme/tags")
                .header(header::AUTHORIZATION, "Bearer op-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"follow-up"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let tag_id = json_body(resp).await["id"].as_str().unwrap().to_string();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/v1/orgs/acme/datasets/default/tags/{tag_id}/apply"
                ))
                .header(header::AUTHORIZATION, "Bearer op-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({"subject_type": "entity", "subject_id": first_entity})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    // Applying is idempotent and answers 200 — the unique index makes a second
    // apply the same row, so there is no 201 semantics to have.
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/duplicates?tag=follow-up",
        ))
        .await
        .unwrap();
    let tagged = json_body(resp).await;
    let tagged_items = tagged["items"].as_array().unwrap();
    assert_eq!(tagged_items.len(), 1, "the include filter names one group");
    assert_eq!(tagged_items[0]["entity_id"], first_entity);
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/duplicates?exclude_tag=follow-up",
        ))
        .await
        .unwrap();
    let excluded = json_body(resp).await;
    let excluded_items = excluded["items"].as_array().unwrap();
    assert!(
        excluded_items
            .iter()
            .all(|g| g["entity_id"].as_str().unwrap() != first_entity),
        "the excluded group is gone: {excluded:?}"
    );
    assert_eq!(excluded_items.len(), groups.len() - 1, "only it is gone");
    // An unknown tag name is honest on both sides: include empties, exclude
    // forbids nothing.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/duplicates?tag=no-such-tag",
        ))
        .await
        .unwrap();
    assert_eq!(json_body(resp).await["items"].as_array().unwrap().len(), 0);

    // Match-scores: base_10 has 19 active scored pairs with evidence.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/match-scores"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let scores = json_body(resp).await;
    let pairs = scores["items"].as_array().unwrap();
    assert_eq!(pairs.len(), 19, "base_10 scores 19 active pairs");
    assert!(pairs[0].get("rec_a_key").is_some());
    assert!(pairs[0].get("match_probability").is_some());
    assert!(pairs[0].get("evidence").is_some());
    // Every scored pair ships the one projection's display integer beside the
    // probability: floor(100·p), the rule the UI renders verbatim.
    assert!(
        pairs.iter().all(|p| {
            let prob = p["match_probability"].as_f64().unwrap();
            p["confidence"].as_i64().unwrap() as f64 == (prob * 100.0).floor()
        }),
        "confidence is the floored 1–100 projection of the shipped probability"
    );

    // Probability band: band_low=0.95 keeps only the high-confidence pairs.
    //
    // The query names here must be the ones the BFF actually forwards —
    // `band_low`/`band_high`, see
    // `frontend/src/app/api/orgs/[org]/match-scores/route.ts` — and NOT whatever
    // this handler happens to prefer. This assertion read `min`/`max` while the
    // BFF sent `band_low`/`band_high`, so the band was dropped on every real
    // request while both this test and the Playwright mock stayed green.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/match-scores?band_low=0.95",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let banded = json_body(resp).await;
    let hi = banded["items"].as_array().unwrap();
    assert!(hi.len() <= pairs.len(), "band never widens the set");
    assert!(
        hi.iter()
            .all(|p| p["match_probability"].as_f64().unwrap() >= 0.95),
        "every banded pair is >= 0.95 (the bound is inclusive)"
    );

    // Proof the band is applied at all, independent of how this fixture's
    // probabilities happen to be distributed: ask for a band strictly above
    // every observed score and require an empty page. A dropped filter returns
    // the full unfiltered set, which a `<=`-style comparison cannot distinguish
    // from a band that legitimately narrowed — which is precisely how the
    // `min`/`max` mismatch stayed invisible here.
    let ceiling = pairs
        .iter()
        .map(|p| p["match_probability"].as_f64().unwrap())
        .fold(f64::NEG_INFINITY, f64::max);
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/match-scores?band_low={}",
            ceiling + 0.001
        )))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let above = json_body(resp).await;
    assert!(
        above["items"].as_array().unwrap().is_empty(),
        "a band above every observed score ({ceiling}) must return nothing, not the unfiltered page"
    );

    // The upper bound shares that contract and had no coverage at all.
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/match-scores?band_high={}",
            ceiling - 0.001
        )))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let below = json_body(resp).await;
    assert!(
        below["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["match_probability"].as_f64().unwrap() <= ceiling - 0.001),
        "band_high is an inclusive upper bound"
    );

    // Records-by-key: look up a real standardized record by its record_key.
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/records?key={some_key}"
        )))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let recs = json_body(resp).await;
    let got = recs["items"].as_array().unwrap();
    assert_eq!(got.len(), 1, "one record for the looked-up key");
    assert_eq!(got[0]["record_key"], some_key);
    assert!(got[0].get("source_system").is_some());
    assert!(got[0]["attributes"].is_object(), "attributes nested");
    assert!(recs["snapshot"].as_i64().unwrap() >= 1);

    // No key params => empty list (not an error).
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/records"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["items"].as_array().unwrap().len(), 0);

    // O7b-2: per-source attribution. The corpus-wide rate says a tenant has a
    // problem; it does not say WHERE it comes from, and the answer is nearly
    // always one feed.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/insights"))
        .await
        .unwrap();
    let series = json_body(resp).await;
    let newest = &series["series"][0];
    let corpus_duplicate_records = newest["duplicate_records"].as_i64().unwrap();
    let corpus_records = newest["records"].as_i64().unwrap();

    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/insights/sources"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let attribution = json_body(resp).await;
    assert_eq!(
        attribution["run_id"], newest["run_id"],
        "with no run named, the newest snapshot's run is the one described"
    );
    let sources = attribution["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 3, "base_10 lands three sources: {sources:?}");

    // The per-source rows and the corpus-wide row are assembled from ONE group
    // computation in one call, so their totals cannot disagree. This is the
    // assertion that proves it — O7a's rule that a snapshot built from several
    // independent reads can describe a corpus that never existed.
    let summed_records: i64 = sources.iter().map(|s| s["records"].as_i64().unwrap()).sum();
    let summed_duplicates: i64 = sources
        .iter()
        .map(|s| s["duplicate_records"].as_i64().unwrap())
        .sum();
    assert_eq!(
        summed_records, corpus_records,
        "the per-source record counts must sum to the corpus total"
    );
    assert_eq!(
        summed_duplicates, corpus_duplicate_records,
        "and so must the duplicate counts"
    );

    // Worst first, because the question this answers is "which feed is causing
    // this" and the answer should be the first row.
    let worst = sources[0]["duplicate_records"].as_i64().unwrap();
    assert!(
        sources
            .iter()
            .all(|s| s["duplicate_records"].as_i64().unwrap() <= worst),
        "sources must be ordered worst first: {sources:?}"
    );
    // A rate is derived on read, and `contributed_groups` is its own number: a
    // source can account for few duplicate RECORDS while touching many groups.
    assert!(sources[0]["duplicate_rate"].is_f64());
    assert!(sources[0]["contributed_groups"].as_i64().unwrap() >= 1);

    // Reviews: run_all populated review_queue with base_10's gray-band pair(s)
    // (probability in [review_low, auto_merge)). The shared-household trap at
    // ~0.857 is one such open gray_band review.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/reviews"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let reviews = json_body(resp).await;
    let review_items = reviews["items"].as_array().unwrap();
    let non_empty = !review_items.is_empty();
    assert!(non_empty, "base_10 has a gray-band review");
    assert_eq!(review_items[0]["reason"], "gray_band");
    assert_eq!(review_items[0]["status"], "open");
    assert_eq!(review_items[0]["subject_type"], "pair");
    let review_id = review_items[0]["id"].as_str().unwrap().to_string();
    let probability = review_items[0]["match_probability"].as_f64().unwrap();

    // O6: the confidence band. A steward with a 40,000-item queue wants the
    // high-confidence tail first, and the queue was FIFO by id with no way to
    // say so.
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/reviews?min_probability={}",
            probability + 0.05
        )))
        .await
        .unwrap();
    let above = json_body(resp).await;
    assert!(
        above["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["match_probability"].as_f64().unwrap() >= probability + 0.05),
        "every row must be inside the band"
    );
    // What the band HIDES is reported, not discovered. A `never_unsatisfiable`
    // escalation carries no probability — it is a structural contradiction, not
    // a scored pair — so it is in no band, and it is the highest-priority item
    // in the queue. The count is present whenever a band is active.
    assert!(
        above["unscored_hidden"].is_i64(),
        "a banded read must say how many unscored items it excluded"
    );
    // ...and absent-band reads are unchanged, nulls included.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/reviews"))
        .await
        .unwrap();
    let unbanded = json_body(resp).await;
    assert_eq!(
        unbanded["items"].as_array().unwrap().len(),
        review_items.len(),
        "no band means the page is exactly what it was before bands existed"
    );
    assert_eq!(unbanded["unscored_hidden"], 0);

    // An inverted band is refused rather than silently returning nothing.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/reviews?min_probability=0.9&max_probability=0.1",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // `status` and `reason` now DO something. The BFF has declared both as
    // passthrough query parameters since the inbox shipped and the server
    // accepted and ignored them — the defect class this program keeps finding,
    // and the reason a filter that is merely declared is worse than none.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/reviews?status=resolved_match",
        ))
        .await
        .unwrap();
    assert_eq!(
        json_body(resp).await["items"].as_array().unwrap().len(),
        0,
        "nothing is resolved yet, so a status filter must return nothing — \
         before this it returned the whole open queue"
    );
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/reviews?reason=gray_band",
        ))
        .await
        .unwrap();
    let by_reason = json_body(resp).await;
    assert_eq!(
        by_reason["items"].as_array().unwrap().len(),
        review_items.len(),
        "every base_10 review is a gray_band one, so this filter keeps them all"
    );
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/reviews?reason=never_unsatisfiable",
        ))
        .await
        .unwrap();
    assert_eq!(
        json_body(resp).await["items"].as_array().unwrap().len(),
        0,
        "and a reason the corpus has none of returns none"
    );

    // review-by-id resolves that review.
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/reviews/{review_id}"
        )))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["id"], review_id);

    // assertions are still empty (no steward writes in a base run).
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/assertions"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["items"].as_array().unwrap().len(), 0);

    // imports: run_all wrote one ingest_batches receipt per source (crm/billing/
    // webforms), each all-new for the base delivery.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/imports"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let imports = json_body(resp).await;
    let rows = imports["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "one receipt per delivered source");
    let total_new: i64 = rows.iter().map(|r| r["new_count"].as_i64().unwrap()).sum();
    assert_eq!(total_new, 23, "base_10 lands 23 new records");
    // `/imports` is a FORWARD keyset cursor, so it answers the oldest page
    // first. That is correct for walking a history and wrong for the "did my
    // file do anything?" panel, which read this endpoint with `?limit=20` and
    // therefore showed the oldest 20 deliveries — past 20 ingest batches a
    // newly delivered source could never appear on it. Pin the direction so the
    // distinction below is a real one.
    let ascending: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
    let mut sorted = ascending.clone();
    sorted.sort_unstable();
    assert_eq!(ascending, sorted, "/imports pages ascending by id");

    // `/imports/recent` answers the other end: newest first, a bare array, the
    // shape `/runs` already uses for a latest-activity read.
    //
    // Coverage limit, stated rather than left implicit: `run_all` stamps one
    // `ingested_at` across the whole delivery, so all three receipts here share
    // a `created_at` and the ordering below only exercises the `id` tiebreak.
    // It does NOT prove ordering by time beats ordering by id — which matters,
    // because the id is `<run_id>:<source_system>` and a run id is only
    // chronological when it is a ULID/UUIDv7. The dev seed's literal
    // `seed-base` sorts above every real one, so an `ORDER BY id DESC` put the
    // OLDEST receipts back on top; that was caught against the seeded dev
    // tenant (31 batches, mixed id shapes), not here. A fixture with two runs
    // at different timestamps and non-monotonic run ids would close the gap.
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/imports/recent"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let recent = json_body(resp).await;
    let recent_rows = recent.as_array().expect("a bare array, like /runs");
    let descending: Vec<&str> = recent_rows
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    let mut expected = ascending.clone();
    expected.reverse();
    assert_eq!(
        descending, expected,
        "/imports/recent is newest first, got {recent}"
    );

    // The bug in one assertion: a capped read must return the LATEST delivery,
    // not the earliest. Both endpoints honour `limit`; they disagree about
    // which end, and only one of them answers the panel's question.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/imports/recent?limit=1",
        ))
        .await
        .unwrap();
    let newest = json_body(resp).await;
    assert_eq!(
        newest.as_array().unwrap().len(),
        1,
        "?limit=1 restricts, got {newest}"
    );
    assert_eq!(
        newest[0]["id"].as_str().unwrap(),
        *ascending.last().unwrap(),
        "the one row must be the newest receipt"
    );
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/imports?limit=1"))
        .await
        .unwrap();
    let oldest = json_body(resp).await;
    assert_eq!(
        oldest["items"][0]["id"].as_str().unwrap(),
        ascending[0],
        "the cursor endpoint still starts at the oldest — unchanged by this fix"
    );

    // The `source` filter survives the new ordering.
    let one_source = recent_rows[0]["source_system"]
        .as_str()
        .unwrap()
        .to_string();
    let resp = app
        .clone()
        .oneshot(op_get(&format!(
            "/v1/orgs/acme/datasets/default/imports/recent?source={one_source}"
        )))
        .await
        .unwrap();
    let filtered = json_body(resp).await;
    let filtered_rows = filtered.as_array().unwrap();
    assert!(
        !filtered_rows.is_empty()
            && filtered_rows
                .iter()
                .all(|r| r["source_system"].as_str() == Some(one_source.as_str())),
        "?source must filter, got {filtered}"
    );

    // Runs: run_all wrote a `runs` ledger row (full mode, succeeded).
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/runs"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let runs = json_body(resp).await;
    let run_arr = runs.as_array().unwrap();
    assert_eq!(run_arr.len(), 1, "run_all recorded one run");
    assert_eq!(run_arr[0]["mode"], "full");
    assert_eq!(run_arr[0]["status"], "succeeded");
    assert!(run_arr[0]["config_hash"].as_str().is_some());
    // PR 1.5b: the per-run auto-merge count. base_10 resolves 23 records to 10
    // entities purely by score (no assertions), so the full run scored at least
    // one pair at or above the auto-merge threshold and it attributes to this run.
    let auto_merged = run_arr[0]["auto_merged_pairs"]
        .as_u64()
        .expect("runs row carries a numeric auto_merged_pairs");
    assert!(
        auto_merged >= 1,
        "the full run auto-merged at least one scored pair, got {auto_merged}"
    );

    // A review by id is a 404 when there's no review_queue / no such review.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/reviews/no-such-review",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Merge-plans (default most_attributes policy): the affected→masters→join
    // query executes. base_10's base resolution emits only `created` events (no
    // merged/member_added), so `affected` — and the plan — is correctly empty;
    // this proves the master-election SQL is valid and runs. (A merge-scenario
    // lake yields rows.)
    let resp = app
        .clone()
        .oneshot(op_get("/v1/orgs/acme/datasets/default/merge-plans"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(json_body(resp).await["items"].is_array());

    // The other config-free policies each execute their own ORDER BY.
    for policy in ["most_recent", "most_complete", "oldest"] {
        let resp = app
            .clone()
            .oneshot(op_get(&format!(
                "/v1/orgs/acme/datasets/default/merge-plans?policy={policy}"
            )))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "policy {policy}");
    }

    // An unknown policy is a 422.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/merge-plans?policy=nonsense",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // CSV format: a text/csv body with the header row.
    let resp = app
        .clone()
        .oneshot(op_get(
            "/v1/orgs/acme/datasets/default/merge-plans?format=csv",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let csv = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(csv.starts_with("entity_id,master_key,member_count,member_records,"));
    assert!(
        csv.lines().next().unwrap().ends_with(",group_confidence"),
        "the export carries the group score as its last column: {}",
        csv.lines().next().unwrap()
    );
    assert!(csv.lines().count() >= 1, "at least the header row");

    // A viewer key can read (viewer+).
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/orgs/acme/api-keys")
                .header(header::AUTHORIZATION, "Bearer op-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"role":"viewer"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let viewer_key = json_body(resp).await["key"].as_str().unwrap().to_string();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v1/orgs/acme/datasets/default/golden-records")
                .header(header::AUTHORIZATION, format!("Bearer {viewer_key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // The new receipts read is viewer+ too, on the same guard as every other
    // read here — the panel it feeds is on a page viewers can open.
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v1/orgs/acme/datasets/default/imports/recent")
                .header(header::AUTHORIZATION, format!("Bearer {viewer_key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let _ = std::fs::remove_dir_all(&tmp);
}
