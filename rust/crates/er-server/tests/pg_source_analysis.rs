//! `POST …/source-analysis` proposes a source's record key, change time,
//! mapping, grain fit and cleanup (#1614), end to end: a real control plane,
//! a real DuckLake whose raw profiles real deliveries wrote, and a local mock
//! of the Anthropic Messages API.
//!
//! What this pins:
//!
//!   * **an account file with unusual headers gets the right key** —
//!     `acct_ref`, from its exact uniqueness — and the right change time, with
//!     AI off (zero calls) as much as on;
//!   * **a contacts file in an account dataset raises the grain warning**,
//!     naming the columns that show it;
//!   * **only statistics and shapes reach the model**: no delivered value is
//!     in any byte the mock received, from a delivered source or a sample;
//!   * the model's reading is merged only where it checks out, and **every
//!     call is metered** under `source_analysis`;
//!   * an own-key org is never billed to the deployment's key: without its
//!     forwarded key there is no call;
//!   * **a store born on #1613's release accepts the new purpose** — the
//!     `0008_ai_usage_purposes` fixup widens a CHECK the reconciler cannot see.
//!
//! Its own file because it creates org `acme` and owns its database. Gated on
//! both `ER_TEST_PG_DSN` and `DEDUPE_E2E_DUCKLAKE=1`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const DEPLOYMENT_KEY: &str = "sk-ant-deployment-test";
const OWN_KEY: &str = "sk-ant-own-test";

/// An account export whose headers the name table half-reads: the key is
/// `acct_ref`, the company `nm_1`, the website `www`.
const LEDGER: &str = "\
acct_ref,nm_1,www,tel_no,town,st,last_mod_dt,tier
A-1001,Acme Inc.,ACME.com,(415) 555-0100,Springfield,CA,2026-01-01,gold
A-1002,Globex Corporation,globex.com,(415) 555-0200,Metropolis,NY,2026-01-02,silver
A-1003,Initech LLC,Initech.COM,(415) 555-0300,Austin,TX,2026-01-03,gold
A-1004,Umbrella Corp,umbrella.com,(415) 555-0400,Raccoon City,MO,2026-01-04,bronze
A-1005,Hooli Systems,hooli.com,(415) 555-0500,Palo Alto,CA,2026-01-05,silver
A-1006,Vandelay Industries,vandelay.com,(415) 555-0600,New York,NY,2026-01-06,gold
A-1007,Stark Industries,stark.com,(415) 555-0700,Malibu,CA,2026-01-07,gold
A-1008,Wayne Enterprises,wayne.com,(415) 555-0800,Gotham,NJ,2026-01-08,silver
A-1009,Soylent Corp,soylent.com,(415) 555-0900,Chicago,IL,2026-01-09,bronze
A-1010,Cyberdyne Systems,cyberdyne.com,(415) 555-1000,Sunnyvale,CA,2026-01-10,gold
A-1011,Tyrell Corporation,tyrell.com,(415) 555-1100,Los Angeles,CA,2026-01-11,silver
A-1012,Wonka Industries,wonka.com,(415) 555-1200,Denver,CO,2026-01-12,gold
";

/// People, with the company each works for — one row per contact: 24 rows,
/// three per company, past the grain rule's 20-row floor (P015, #1612).
const CONTACTS: &str = "\
contact_id,first_name,last_name,email,company,title,updated
C-1,Jane,Doe,jane.doe@acme.com,Acme Inc.,CFO,2026-02-01
C-2,Rick,Roe,rick.roe@globex.com,Globex Corporation,CTO,2026-02-02
C-3,Cara,Major,cara.major@initech.com,Initech LLC,VP Sales,2026-02-03
C-4,Finn,Minor,finn.minor@hooli.com,Hooli Systems,Engineer,2026-02-04
C-5,Jane,Smith,jane.smith@stark.com,Stark Industries,Analyst,2026-02-05
C-6,Rick,Jones,rick.jones@wayne.com,Wayne Enterprises,Manager,2026-02-06
C-7,Cara,Lee,cara.lee@soylent.com,Soylent Corp,Designer,2026-02-07
C-8,Finn,Kim,finn.kim@wonka.com,Wonka Industries,CEO,2026-02-08
C-9,John,Jones,john.jones@acme.com,Acme Inc.,CTO,2026-02-09
C-10,Ann,Lee,ann.lee@globex.com,Globex Corporation,VP Sales,2026-02-10
C-11,Dan,Kim,dan.kim@initech.com,Initech LLC,Engineer,2026-02-11
C-12,Gail,Park,gail.park@hooli.com,Hooli Systems,Analyst,2026-02-12
C-13,John,Diaz,john.diaz@stark.com,Stark Industries,Manager,2026-02-13
C-14,Ann,Wolf,ann.wolf@wayne.com,Wayne Enterprises,Designer,2026-02-14
C-15,Dan,Hale,dan.hale@soylent.com,Soylent Corp,CEO,2026-02-15
C-16,Gail,Doe,gail.doe@wonka.com,Wonka Industries,CFO,2026-02-16
C-17,Mary,Wolf,mary.wolf@acme.com,Acme Inc.,VP Sales,2026-02-17
C-18,Bob,Hale,bob.hale@globex.com,Globex Corporation,Engineer,2026-02-18
C-19,Eve,Doe,eve.doe@initech.com,Initech LLC,Analyst,2026-02-19
C-20,Hank,Roe,hank.roe@hooli.com,Hooli Systems,Manager,2026-02-20
C-21,Mary,Major,mary.major@stark.com,Stark Industries,Designer,2026-02-21
C-22,Bob,Minor,bob.minor@wayne.com,Wayne Enterprises,CEO,2026-02-22
C-23,Eve,Smith,eve.smith@soylent.com,Soylent Corp,CFO,2026-02-23
C-24,Hank,Jones,hank.jones@wonka.com,Wonka Industries,CTO,2026-02-24
";

/// Values from the files that must never reach the model.
const DELIVERED_VALUES: &[&str] = &[
    "Acme",
    "ACME",
    "acme.com",
    "Globex",
    "555-0100",
    "Springfield",
    "A-1001",
    "Jane",
    "Doe",
    "jane.doe",
    "CFO",
    "C-1",
    "2026-01-01",
    "Initech",
];

/// The two sources, as configured. Spliced into the account fixture's config
/// in place of its own `sources:` block.
const SOURCES: &str = "\
sources:
  ledger:
    adapter: csv
    priority_rank: 1
    record_id_column: acct_ref
    updated_at_column: last_mod_dt
    date_format: \"%Y-%m-%d\"
    columns:
      company_name: nm_1
      domain:       www
      phone:        tel_no
      addr_city:    town
      addr_region:  st
  contacts:
    adapter: csv
    priority_rank: 2
    record_id_column: contact_id
    updated_at_column: updated
    date_format: \"%Y-%m-%d\"
    columns:
      company_name: company

";

/// The account fixture's config with [`SOURCES`] for its sources.
fn config() -> String {
    let fixture = std::fs::read_to_string(repo_fixture("acct_base/config.yaml")).unwrap();
    let start = fixture
        .find("sources:\n")
        .expect("the fixture declares sources");
    let end = fixture
        .find("blocking:\n")
        .expect("blocking follows the sources");
    assert!(
        start < end,
        "the fixture's sources come before its blocking"
    );
    format!("{}{SOURCES}{}", &fixture[..start], &fixture[end..])
}

fn repo_fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

fn op(method: &str, uri: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn call(router: &axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let resp = router.clone().oneshot(request).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Land both deliveries through the real ingest stage, which profiles each.
fn deliver(catalog: &str, data_path: &str) {
    let session = er_cli::open_lake(catalog, data_path).unwrap();
    let config = er_config::load_config_str(&config()).unwrap();
    let deliveries = vec![
        ("ledger".to_string(), LEDGER.to_string()),
        ("contacts".to_string(), CONTACTS.to_string()),
    ];
    let model_json = std::fs::read_to_string(repo_fixture("acct_model_v1.json")).unwrap();
    let tf_csv = repo_fixture("acct_model_v1.tf.csv");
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
        lexicon: &[],
        ignore_words: &[],
        deliveries: &deliveries,
        model: &model,
        run_id: "01SOURCEANALYSIS0000000000",
        ingested_at: "2026-03-01 00:00:00",
        scored_at: "2026-03-01 00:00:00",
        run_at: "2026-03-01 00:00:00",
    };
    er_cli::stage_ingest(&session, &config, &inputs).unwrap();
}

/// What the mock saw: each request's raw bytes and key.
#[derive(Default)]
struct Seen {
    bodies: Vec<String>,
    keys: Vec<String>,
}

/// A Messages API that answers every call with the same reading: the company
/// and website mappings the name table missed, a cleanup, and a `fits` — plus
/// two answers validation must drop (a column not in the file, a repeating
/// key).
async fn start_mock(seen: Arc<Mutex<Seen>>) -> String {
    let route = axum::routing::post(
        move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
            let seen = Arc::clone(&seen);
            async move {
                let mut log = seen.lock().unwrap();
                log.bodies.push(String::from_utf8_lossy(&body).into_owned());
                log.keys.push(
                    headers
                        .get("x-api-key")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string(),
                );
                let answer = json!({
                    "record_key": [
                        { "column": "acct_ref", "confidence": 0.97, "reason": "Unique per row." },
                        { "column": "tier", "confidence": 0.8, "reason": "Short codes." },
                    ],
                    "updated_at": [],
                    "mappings": [
                        { "attribute": "company_name", "column": "nm_1", "confidence": 0.9, "reason": "Company-shaped." },
                        { "attribute": "domain", "column": "www", "confidence": 0.92, "reason": "Domain-shaped." },
                        { "attribute": "addr_postal", "column": "ghost", "confidence": 0.9, "reason": "Not there." },
                    ],
                    "cleanup": [
                        { "attribute": "domain", "op": "lower", "chars": "", "reason": "Case varies." },
                    ],
                    "grain_fit": { "fits": true, "confidence": 0.8, "reason": "Accounts.", "evidence": [] },
                });
                axum::Json(json!({
                    "id": "msg_test", "type": "message", "role": "assistant",
                    "model": "claude-opus-5-5",
                    "content": [{ "type": "text", "text": answer.to_string() }],
                    "stop_reason": "end_turn",
                    "usage": { "input_tokens": 900, "output_tokens": 120 },
                }))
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

fn columns_of(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|c| c["column"].as_str().unwrap().to_string())
        .collect()
}

fn mapping_of(body: &Value) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = body["mappings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["attribute"].as_str().unwrap().to_string(),
                m["column"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    pairs.sort();
    pairs
}

/// Exercise the published customer operation with AI configured for this org.
async fn check_header_proposal(router: &axum::Router, customer: &axum::Router, steward: &str) {
    let uri = "/v1/orgs/acme/datasets/accts/source-mapping";
    let names =
        json!({"columns":["source_id","City","Website","first_name","Company","updated_at"]});
    let request = |uri: &str, body: &Value, auth: &str| {
        let mut req = op("POST", uri, body);
        req.headers_mut()
            .insert(header::AUTHORIZATION, auth.parse().unwrap());
        req
    };
    let (status, proposal) = call(customer, request(uri, &names, steward)).await;
    assert_eq!(status, StatusCode::OK, "{proposal}");
    assert_eq!(
        proposal,
        json!({
            "entity_type":"account",
            "record_id_column":"source_id",
            "updated_at_column":"updated_at",
            "mappings":[
                {"attribute":"company_name","column":"Company"},
                {"attribute":"domain","column":"Website"},
                {"attribute":"addr_city","column":"City"}
            ]
        })
    );
    let (status, internal) = call(router, op("POST", uri, &names)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(internal, proposal);
    for invalid in [
        json!({"columns":[]}),
        json!({"columns":[" "]}),
        json!({"columns":["id"],"rows":[["1"]]}),
    ] {
        assert_eq!(
            call(customer, request(uri, &invalid, steward)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    for path in [
        uri.replace("acme", "other"),
        uri.replace("accts", "missing"),
    ] {
        assert_eq!(
            call(customer, request(&path, &names, steward)).await.0,
            StatusCode::NOT_FOUND
        );
    }
    let (status, viewer) = call(
        router,
        op("POST", "/v1/orgs/acme/api-keys", &json!({"role":"viewer"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let auth = format!("Bearer {}", viewer["key"].as_str().unwrap());
    assert_eq!(
        call(customer, request(uri, &names, &auth)).await.0,
        StatusCode::FORBIDDEN
    );
}

async fn purpose_check(client: &tokio_postgres::Client) -> String {
    client
        .query_one(
            "SELECT pg_get_constraintdef(c.oid) FROM pg_constraint c
             JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
             WHERE c.conrelid = 'public.ai_usage_records'::regclass AND c.contype = 'c'
               AND a.attname = 'purpose'",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn source_analysis_proposes_key_mapping_and_grain_from_statistics_and_shapes_only() {
    let Some(db) = common::fresh_db("source_analysis").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the source-analysis e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    // A store born on #1613's release: the purpose CHECK knows one value and
    // the fixup has not run. The next boot must widen it.
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    client
        .batch_execute(
            "DO $$ DECLARE n name; BEGIN
               FOR n IN SELECT c.conname FROM pg_constraint c
                 JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
                 WHERE c.conrelid = 'public.ai_usage_records'::regclass AND c.contype = 'c'
                   AND a.attname = 'purpose'
               LOOP EXECUTE format('ALTER TABLE public.ai_usage_records DROP CONSTRAINT %I', n);
               END LOOP; END $$;
             ALTER TABLE public.ai_usage_records ADD CHECK (purpose IN ('review_adjudicate'));
             DELETE FROM public.fixups WHERE name = '0008_ai_usage_purposes';",
        )
        .await
        .unwrap();
    assert!(!purpose_check(&client).await.contains("source_analysis"));
    pg::ensure_schema(&mut client).await.unwrap();
    let widened = purpose_check(&client).await;
    assert!(
        widened.contains("source_analysis") && widened.contains("review_adjudicate"),
        "the fixup re-syncs the CHECK from the catalog: {widened}"
    );

    let tmp = std::env::temp_dir().join(format!("er_source_analysis_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let config_path = tmp.join("acme.yaml").to_string_lossy().into_owned();
    std::fs::write(&config_path, config()).unwrap();
    deliver(&catalog, &data_path);

    let seen = Arc::new(Mutex::new(Seen::default()));
    let mock_url = start_mock(Arc::clone(&seen)).await;
    let state = AppState::with_pg("op-secret".to_string(), dsn.clone()).with_anthropic(Some(
        er_server::ai_review::Deployment::Anthropic {
            api_key: DEPLOYMENT_KEY.to_string(),
            base_url: mock_url,
        },
    ));
    let customer = er_server::customer_api::app(
        state
            .clone()
            .with_web_vault("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
            .unwrap(),
    );
    let router = app(state);
    let env = json!({ "ER_LAKE_CATALOG": catalog, "ER_LAKE_DATA_PATH": data_path });
    let (status, _) = call(
        &router,
        op(
            "POST",
            "/v1/orgs",
            &json!({ "name": "acme", "config_path": config_path, "env": env }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, created) = call(
        &router,
        op(
            "POST",
            "/v1/orgs/acme/datasets",
            &json!({
                "name": "accts", "display_name": "Accounts", "entity_type": "account",
                "config_path": config_path, "env": env,
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let dataset_id = pg::get_dataset(&client, &org_id, "accts")
        .await
        .unwrap()
        .unwrap()
        .id;
    let uri = "/v1/orgs/acme/datasets/accts/source-analysis";
    let set_ai = |body: Value| {
        let router = router.clone();
        async move {
            let (status, out) = call(&router, op("PUT", "/v1/orgs/acme/ai-settings", &body)).await;
            assert_eq!(status, StatusCode::OK, "{out}");
        }
    };

    // ── AI off: the statistics alone find the key and the change time ──────
    set_ai(json!({ "enabled": false })).await;
    let (status, off) = call(&router, op("POST", uri, &json!({ "source": "ledger" }))).await;
    assert_eq!(status, StatusCode::OK, "{off}");
    assert_eq!(off["ai_status"], "off");
    assert!(off["ai_detail"].as_str().unwrap().contains("switched off"));
    assert_eq!(off["entity_type"], "account");
    assert_eq!(off["row_count"], 12);
    assert!(off["profile_run_id"].is_string());
    assert_eq!(columns_of(&off["record_key"]), vec!["acct_ref"]);
    assert_eq!(off["record_key"][0]["basis"], "profile");
    assert_eq!(columns_of(&off["updated_at"]), vec!["last_mod_dt"]);
    assert_eq!(
        mapping_of(&off),
        vec![
            ("addr_city".to_string(), "town".to_string()),
            ("phone".to_string(), "tel_no".to_string()),
        ],
        "the name table maps what it can read, and AI off adds nothing"
    );
    assert_eq!(off["grain"], json!([]));
    assert_eq!(seen.lock().unwrap().bodies.len(), 0, "AI off makes no call");

    // ── AI on: the model fills the gaps; validation drops what fails ──────
    set_ai(json!({ "enabled": true })).await;
    let (status, on) = call(&router, op("POST", uri, &json!({ "source": "ledger" }))).await;
    assert_eq!(status, StatusCode::OK, "{on}");
    assert_eq!(on["ai_status"], "answered", "{on}");
    assert!(on["ai_detail"].is_null());
    assert_eq!(
        columns_of(&on["record_key"]),
        vec!["acct_ref"],
        "`tier` repeats, so no model can make it a key"
    );
    assert_eq!(on["record_key"][0]["basis"], "model");
    assert_eq!(
        mapping_of(&on),
        vec![
            ("addr_city".to_string(), "town".to_string()),
            ("company_name".to_string(), "nm_1".to_string()),
            ("domain".to_string(), "www".to_string()),
            ("phone".to_string(), "tel_no".to_string()),
        ],
        "the configured mapping, recovered; the column not in the file is dropped"
    );
    assert_eq!(on["cleanup"][0]["attribute"], "domain");
    assert_eq!(on["cleanup"][0]["rule"], json!({ "op": "lower" }));
    // The rule is one `er_config` itself accepts.
    let _: er_config::TransformRule =
        serde_json::from_value(on["cleanup"][0]["rule"].clone()).unwrap();

    // ── a contacts file in an account dataset ──────────────────────────────
    let (status, contacts) = call(&router, op("POST", uri, &json!({ "source": "contacts" }))).await;
    assert_eq!(status, StatusCode::OK, "{contacts}");
    // The dataset grain rule measured the delivery at ingest (P015, #1612):
    // its finding is on the raw profile, and it is the analysis' warning.
    assert!(
        contacts["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["code"] == "P015"),
        "{contacts}"
    );
    let grain = contacts["grain"].as_array().unwrap();
    assert_eq!(grain.len(), 1, "{contacts}");
    assert_eq!(grain[0]["code"], "finer_grain");
    assert_eq!(grain[0]["basis"], "profile");
    assert!(
        grain[0]["message"]
            .as_str()
            .unwrap()
            .contains("looks finer than one row per account"),
        "{contacts}"
    );
    assert_eq!(
        grain[0]["evidence"],
        json!(["company", "first_name", "last_name", "title"])
    );
    assert_eq!(columns_of(&contacts["record_key"])[0], "contact_id");

    // ── a sample: its shapes are re-shaped before they leave ───────────────
    let (status, sampled) = call(
        &router,
        op(
            "POST",
            uri,
            &json!({ "sample": { "row_count": 200, "columns": [
                { "name": "acct_ref", "fill_rate": 1.0, "distinct_ratio": 1.0, "shapes": ["a-9"] },
                { "name": "mail", "fill_rate": 0.9, "shapes": ["jane.doe@acme.com"] },
            ] } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sampled}");
    assert!(sampled["source"].is_null() && sampled["profile_run_id"].is_null());
    assert_eq!(columns_of(&sampled["record_key"]), vec!["acct_ref"]);

    // ── nothing but statistics and shapes reached the model ────────────────
    {
        let log = seen.lock().unwrap();
        assert_eq!(log.bodies.len(), 3, "one call per AI-on analysis");
        for body in &log.bodies {
            for value in DELIVERED_VALUES {
                assert!(
                    !body.contains(value),
                    "a delivered value reached the model: {value:?} in {body}"
                );
            }
        }
        assert!(
            log.bodies[2].contains("a.a@a.a"),
            "the sample's value left as its shape"
        );
        assert!(
            log.bodies[0].contains("nm_1"),
            "column names are the question"
        );
        assert!(log.keys.iter().all(|k| k == DEPLOYMENT_KEY));
    }

    // ── every call is metered, one row per request ─────────────────────────
    let metered = client
        .query(
            "SELECT job_id, calls, abstentions, input_tokens FROM public.ai_usage_records
             WHERE dataset_id = $1 AND purpose = 'source_analysis'",
            &[&dataset_id],
        )
        .await
        .unwrap();
    assert_eq!(metered.len(), 3);
    for row in &metered {
        assert!(row.get::<_, String>(0).starts_with("request:"));
        assert_eq!(row.get::<_, i64>(1), 1);
        assert_eq!(row.get::<_, i64>(2), 0);
        assert_eq!(row.get::<_, i64>(3), 900);
    }

    // ── an own-key org: its forwarded key, or no call at all ───────────────
    set_ai(json!({ "enabled": true, "own_key": true })).await;
    let (status, unkeyed) = call(&router, op("POST", uri, &json!({ "source": "ledger" }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        unkeyed["ai_status"], "no_key",
        "never the deployment's key: {unkeyed}"
    );
    assert_eq!(seen.lock().unwrap().bodies.len(), 3);
    let mut keyed = op("POST", uri, &json!({ "source": "ledger" }));
    keyed
        .headers_mut()
        .insert("x-er-ai-key", OWN_KEY.parse().unwrap());
    let (status, own) = call(&router, keyed).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(own["ai_status"], "answered");
    assert_eq!(seen.lock().unwrap().keys.last().unwrap(), OWN_KEY);

    // A direct customer uses the key already sealed for acme by the web
    // vault. A missing envelope must never bill the deployment credential.
    common::migrate_web_schema(&client).await;
    let (status, minted) = call(
        &router,
        op("POST", "/v1/orgs/acme/api-keys", &json!({"role":"steward"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let bearer = format!("Bearer {}", minted["key"].as_str().unwrap());
    let direct = || {
        let mut request = op("POST", uri, &json!({"source":"ledger"}));
        request
            .headers_mut()
            .insert(header::AUTHORIZATION, bearer.parse().unwrap());
        request
    };
    let before = seen.lock().unwrap().keys.len();
    check_header_proposal(&router, &customer, &bearer).await;
    assert_eq!(seen.lock().unwrap().keys.len(), before);
    let (status, missing) = call(&customer, direct()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(missing["ai_status"], "no_key");
    assert_eq!(seen.lock().unwrap().keys.len(), before);

    // Sealed by Node AES-256-GCM using AAD acme + NUL + ai.
    client
        .execute(
            "INSERT INTO erweb.org_ai_settings (org,enabled,updated_by,ciphertext,nonce)
         VALUES ('acme',true,'fixture',decode($1,'hex'),decode($2,'hex'))",
            &[
                &"216bae6fb097a736e02ef3eeddc41308faf824e950d2a9e21750f2fb69602e60fd",
                &"000102030405060708090a0b",
            ],
        )
        .await
        .unwrap();
    let (status, answered) = call(&customer, direct()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answered["ai_status"], "answered");
    assert_eq!(
        seen.lock().unwrap().keys.last().unwrap(),
        "fixture-model-key"
    );

    // ── refusals ───────────────────────────────────────────────────────────
    let (status, never) = call(&router, op("POST", uri, &json!({ "source": "billing" }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{never}");
    let (status, _) = call(&router, op("POST", uri, &json!({}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &router,
        op(
            "POST",
            uri,
            &json!({ "source": "ledger", "sample": { "row_count": 1, "columns": [] } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
