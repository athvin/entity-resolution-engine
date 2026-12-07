//! `POST …/survivorship/suggest` suggests a rule chain per golden attribute
//! and a source trust order from each source's field quality (#1617), end to
//! end: a real control plane, a real DuckLake holding standardized records and
//! entity membership, and a local mock of the Anthropic Messages API.
//!
//! The fixture is the acceptance's: three sources over twenty people, where
//! `crm`'s emails are stale (its records are the oldest) and `billing`'s phones
//! are stale (although its records are the newest). What this pins:
//!
//!   * **email gets `recency`, phone gets the fresher source** — `source_priority`
//!     first, with `crm` and `webforms` trusted ahead of `billing` — each with
//!     its reason, from the statistics alone (AI off, zero calls);
//!   * **only statistics reach the model**: no seeded value is in any byte the
//!     mock received;
//!   * every call is metered under `survivorship_suggest`, and a store born
//!     before this release accepts that purpose (fixup `0009`).
//!
//! Its own file because it creates org `acme` and owns its database. Gated on
//! both `ER_TEST_PG_DSN` and `DEDUPE_E2E_DUCKLAKE=1`.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const STD_DDL: &str = include_str!("../../er-entities/ddl/lake/int_std_records.sql");
const MEMBERSHIP_DDL: &str = include_str!("../../er-entities/ddl/lake/entity_membership.sql");

/// Twenty people.
const PEOPLE: usize = 20;

/// One standardized record and its membership, as SQL values.
fn record(
    person: usize,
    source: &str,
    email: &str,
    phone: &str,
    updated: &str,
) -> (String, String) {
    let key = format!("{source}:{person:02}");
    let std = format!(
        "('{source}-{person:02}', '{key}', '{source}', '{person:02}', 'h{person}', '1',
          'Name{person:02}', 'Family{person:02}', [], '{email}', true, '{phone}', true,
          '1', 'Main St', NULL, 'Springfield', 'IL', '62701', DATE '1980-01-01', NULL,
          TIMESTAMP '{updated}', 'b1', TIMESTAMP '{updated}', now(), now())"
    );
    let member = format!(
        "('m-{key}', '{source}', '{person:02}', '{key}', 'E{person:02}', now(), 'r1', now(), now())"
    );
    (std, member)
}

/// Seed the lake: `crm` (oldest) holds stale emails, `billing` (newest) stale
/// phones, `webforms` (in between) agrees with the current value of both.
fn seed(catalog: &str, data_path: &str) {
    let session = er_cli::open_lake(catalog, data_path).unwrap();
    session.execute_batch(STD_DDL).unwrap();
    session.execute_batch(MEMBERSHIP_DDL).unwrap();
    let mut std_rows = Vec::new();
    let mut member_rows = Vec::new();
    for p in 1..=PEOPLE {
        for (source, email, phone, updated) in [
            (
                "crm",
                format!("old{p}@x.example"),
                format!("+1555000{p:04}"),
                "2025-01-01 00:00:00",
            ),
            (
                "billing",
                format!("cur{p}@x.example"),
                format!("+1999000{p:04}"),
                "2026-03-01 00:00:00",
            ),
            (
                "webforms",
                format!("cur{p}@x.example"),
                format!("+1555000{p:04}"),
                "2025-06-01 00:00:00",
            ),
        ] {
            let (std, member) = record(p, source, &email, &phone, updated);
            std_rows.push(std);
            member_rows.push(member);
        }
    }
    session
        .execute_batch(&format!(
            "INSERT INTO lake.main.int_std_records VALUES {};
             INSERT INTO lake.main.entity_membership VALUES {};",
            std_rows.join(",\n"),
            member_rows.join(",\n")
        ))
        .unwrap();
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

/// A Messages API that confirms the phone chain and adds nothing else.
async fn start_mock(seen: Arc<Mutex<Vec<String>>>) -> String {
    let route = axum::routing::post(move |body: axum::body::Bytes| {
        let seen = Arc::clone(&seen);
        async move {
            seen.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&body).into_owned());
            let answer = json!({
                "rules": [
                    { "attribute": "phone_e164", "rules": ["source_priority", "recency"],
                      "confidence": 0.93, "reason": "billing's phones disagree with both others." },
                ],
                "trust": { "order": [], "reason": "Keep the statistics' order." },
            });
            axum::Json(json!({
                "id": "msg_test", "type": "message", "role": "assistant",
                "model": "claude-opus-5-5",
                "content": [{ "type": "text", "text": answer.to_string() }],
                "stop_reason": "end_turn",
                "usage": { "input_tokens": 1500, "output_tokens": 90 },
            }))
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

fn rule<'a>(body: &'a Value, attribute: &str) -> Option<&'a Value> {
    body["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["attribute"] == attribute)
}

#[tokio::test]
async fn survivorship_suggestion_reads_field_quality_and_sends_only_statistics() {
    let Some(db) = common::fresh_db("survivorship_suggest").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the survivorship suggestion e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    // A store whose purpose CHECK predates `survivorship_suggest`.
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
             ALTER TABLE public.ai_usage_records
               ADD CHECK (purpose IN ('review_adjudicate', 'source_analysis'));
             DELETE FROM public.fixups WHERE name = '0009_ai_usage_purposes_survivorship';",
        )
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let tmp = std::env::temp_dir().join(format!("er_surv_suggest_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let config_path = tmp.join("acme.yaml").to_string_lossy().into_owned();
    std::fs::write(&config_path, TEST_YAML).unwrap();
    seed(&catalog, &data_path);

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mock_url = start_mock(Arc::clone(&seen)).await;
    let router = app(
        AppState::with_pg("op-secret".to_string(), dsn.clone()).with_anthropic(Some(
            er_server::ai_review::Deployment::Anthropic {
                api_key: "sk-ant-deployment-test".to_string(),
                base_url: mock_url,
            },
        )),
    );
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
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let ds = common::default_dataset(&client, "acme").await;
    let uri = "/v1/orgs/acme/datasets/default/survivorship/suggest";
    let draft = json!({ "yaml": TEST_YAML });

    // ── AI off: the statistics alone ──────────────────────────────────────
    let (status, _) = call(
        &router,
        op(
            "PUT",
            "/v1/orgs/acme/ai-settings",
            &json!({ "enabled": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, off) = call(&router, op("POST", uri, &draft)).await;
    assert_eq!(status, StatusCode::OK, "{off}");
    assert_eq!(off["ai_status"], "off");
    assert!(
        off["ai_detail"]
            .as_str()
            .unwrap()
            .contains("sources' statistics")
    );

    let email = rule(&off, "email").expect("email is suggested");
    assert_eq!(
        email["current"],
        json!(["validated", "source_priority", "recency"])
    );
    assert_eq!(email["suggested"], json!(["recency", "source_priority"]));
    assert!(
        email["reason"]
            .as_str()
            .unwrap()
            .contains("most recent record"),
        "{email}"
    );
    let phone = rule(&off, "phone_e164").expect("phone is suggested");
    assert_eq!(phone["suggested"], json!(["source_priority", "recency"]));
    assert!(
        phone["reason"].as_str().unwrap().contains("billing"),
        "{phone}"
    );
    let order: Vec<&str> = off["trust"]["order"]
        .as_array()
        .expect("a trust order")
        .iter()
        .map(|r| r["source"].as_str().unwrap())
        .collect();
    assert_eq!(order, vec!["crm", "webforms", "billing"]);
    assert_eq!(off["trust"]["order"][2]["current_rank"], 2);
    // Nobody disagrees on names, birth dates or the address: left alone.
    for untouched in ["given_name", "family_name", "birth_date", "address"] {
        assert!(rule(&off, untouched).is_none(), "{untouched}: {off}");
    }
    let stat = off["statistics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["attribute"] == "email" && s["source"] == "crm")
        .unwrap();
    assert_eq!(stat["agreement"], json!(0.0));
    assert_eq!(seen.lock().unwrap().len(), 0, "AI off makes no call");

    // ── AI on: the model confirms; only statistics crossed the wire ───────
    let (status, _) = call(
        &router,
        op(
            "PUT",
            "/v1/orgs/acme/ai-settings",
            &json!({ "enabled": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, on) = call(&router, op("POST", uri, &draft)).await;
    assert_eq!(status, StatusCode::OK, "{on}");
    assert_eq!(on["ai_status"], "answered", "{on}");
    assert_eq!(rule(&on, "phone_e164").unwrap()["basis"], "model");
    assert_eq!(rule(&on, "email").unwrap()["basis"], "profile");
    {
        let bodies = seen.lock().unwrap();
        assert_eq!(bodies.len(), 1);
        for value in [
            "old1@",
            "cur1@",
            "+1555000",
            "+1999000",
            "Name01",
            "Family01",
            "Main St",
            "Springfield",
            "1980-01-01",
        ] {
            assert!(
                !bodies[0].contains(value),
                "a value reached the model: {value}"
            );
        }
        assert!(
            bodies[0].contains("phone_e164"),
            "attribute names are the question"
        );
    }
    let metered: i64 = client
        .query_one(
            "SELECT count(*) FROM public.ai_usage_records
             WHERE org_id = $1 AND dataset_id = $2 AND purpose = 'survivorship_suggest'
               AND job_id LIKE 'request:%'",
            &[&org_id, &ds],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(metered, 1);

    // ── the active config is the default; a draft that does not load is 422
    let (status, active) = call(&router, op("POST", uri, &json!({}))).await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CONFLICT,
        "{status}: {active}"
    );
    let (status, _) = call(
        &router,
        op("POST", uri, &json!({ "yaml": "not: [a config" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
