//! The config studio's assistants on er-server (#1717): explain one rule,
//! draft a change from a sentence, propose a starting matching config.
//!
//! Over real Postgres and a local mock of the Messages API. What this pins:
//!
//! - what the model sees: one rule's text for an explanation, the PUBLISHED
//!   config for a draft, the mapped attribute names for a starter;
//! - a drafted document is checked with the workspace's own config loader, so
//!   a draft that would fail at publish comes back as a 502 with the reason,
//!   and an unchanged one as `drafted: false`;
//! - a starter may only propose matching, on attributes the sources map;
//! - nothing is stored — the caller stores the draft;
//! - every call is metered under its purpose, abstentions counted;
//! - AI off is a 409, no key a 503, an own-key org's forwarded key is the one
//!   used, and the lattice holds (a viewer explains, an admin drafts).
//!
//! Its own file because it creates org `acme` and owns its database.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const DEFAULT_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const DEPLOYMENT_KEY: &str = "sk-deployment-config-assist";
const OWN_KEY: &str = "sk-own-config-assist";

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
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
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
    keys: Vec<String>,
    answers: VecDeque<Value>,
}

fn answered(answer: &Value) -> Value {
    json!({
        "id": "msg_test", "type": "message", "role": "assistant",
        "model": "claude-opus-5-5",
        "content": [{ "type": "text", "text": answer.to_string() }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 400, "output_tokens": 60 },
    })
}

async fn start_mock(mock: Arc<Mutex<Mock>>) -> String {
    let route = axum::routing::post(
        move |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| {
            let mock = Arc::clone(&mock);
            async move {
                let mut state = mock.lock().unwrap();
                state.bodies.push(body);
                state.keys.push(
                    headers
                        .get("x-api-key")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string(),
                );
                let reply = state.answers.pop_front().expect("an answer queued");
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

fn system_and_user(body: &Value) -> (String, String) {
    let system = match &body["system"] {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    (system, body["messages"][0]["content"].to_string())
}

#[tokio::test]
async fn the_config_assistants_explain_draft_and_propose_through_er_ai_metered() {
    let Some(db) = common::fresh_db("config_assist").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let mock = Arc::new(Mutex::new(Mock::default()));
    let mock_url = start_mock(Arc::clone(&mock)).await;
    let router = app(
        AppState::with_pg("op-secret".to_string(), dsn.clone()).with_anthropic(Some(
            er_server::ai_review::Deployment::Anthropic {
                api_key: DEPLOYMENT_KEY.to_string(),
                base_url: mock_url,
            },
        )),
    );
    let config_path =
        std::env::temp_dir().join(format!("er_config_assist_{}.yaml", std::process::id()));
    std::fs::write(&config_path, DEFAULT_YAML).unwrap();
    let (status, _) = call(
        &router,
        req(
            "POST",
            "/v1/orgs",
            "op-secret",
            &json!({ "name": "acme", "config_path": config_path.to_string_lossy() }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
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
    let admin = mint("admin").await;
    let viewer = mint("viewer").await;
    let base = "/v1/orgs/acme/datasets/default/config";
    let explain = format!("{base}/explain");
    let draft = format!("{base}/draft");
    let starter = format!("{base}/starter");
    let rule = json!({ "block": "thresholds", "rule": "thresholds:\n  auto_merge: 0.95\n" });

    // ── nothing published: a draft and a starter have nothing to start from ─
    let (status, out) = call(
        &router,
        req(
            "POST",
            &draft,
            &admin,
            &json!({ "instruction": "raise auto_merge" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(
        out["detail"]
            .as_str()
            .unwrap()
            .contains("no published configuration")
    );

    // Publish v1 by pointer: what is published is the subject here, not how.
    let (status, out) = call(
        &router,
        req(
            "POST",
            &format!("{base}/versions"),
            &admin,
            &json!({ "yaml": DEFAULT_YAML }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{out}");
    client
        .execute(
            "UPDATE public.datasets SET active_config_version = 1 WHERE name = 'default'",
            &[],
        )
        .await
        .unwrap();

    // ── the lattice: a viewer explains, never drafts ───────────────────────
    for path in [&draft, &starter] {
        let (status, out) = call(
            &router,
            req("POST", path, &viewer, &json!({ "instruction": "x" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {out}");
    }
    let (status, out) = call(
        &router,
        req(
            "POST",
            &explain,
            &viewer,
            &json!({ "block": "sources", "rule": "x: 1" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out}");
    let (status, out) = call(
        &router,
        req("POST", &draft, &admin, &json!({ "instruction": "   " })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out}");
    assert!(
        mock.lock().unwrap().bodies.is_empty(),
        "no call for a refusal"
    );

    // ── explain: one rule, and only that rule, reaches the model ──────────
    mock.lock().unwrap().answers.push_back(answered(
        &json!({ "explanation": "  Pairs above 0.95 merge.  " }),
    ));
    let (status, out) = call(&router, req("POST", &explain, &viewer, &rule)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["explanation"], "Pairs above 0.95 merge.");
    assert_eq!(out["abstention"], Value::Null);
    {
        let seen = mock.lock().unwrap();
        let (system, user) = system_and_user(&seen.bodies[0]);
        assert!(system.contains("from the thresholds block"));
        assert!(user.contains("auto_merge: 0.95"));
        assert!(
            !user.contains("crm_id"),
            "never the rest of the config: {user}"
        );
        assert_eq!(seen.bodies[0]["output_config"]["effort"], "low");
        assert_eq!(seen.keys[0], DEPLOYMENT_KEY);
    }

    // ── draft: the published config in, a checked whole document out ──────
    let changed = DEFAULT_YAML.replace("auto_merge: 0.95", "auto_merge: 0.97");
    let broken = DEFAULT_YAML.replace("auto_merge: 0.95", "auto_merge: [not, a, number]");
    {
        let mut m = mock.lock().unwrap();
        m.answers.push_back(answered(
            &json!({ "yaml": changed, "summary": "Raised auto_merge to 0.97." }),
        ));
        m.answers.push_back(answered(
            &json!({ "yaml": DEFAULT_YAML, "summary": "Which threshold did you mean?" }),
        ));
        m.answers.push_back(answered(
            &json!({ "yaml": broken, "summary": "Changed it." }),
        ));
        m.answers.push_back(answered(
            &json!({ "yaml": "thresholds:\n  auto_merge: 0.9\n", "summary": "A fragment." }),
        ));
    }
    let ask = json!({ "instruction": "raise auto_merge to 0.97" });
    let (status, out) = call(&router, req("POST", &draft, &admin, &ask)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["drafted"], true);
    assert_eq!(out["yaml"], changed.as_str());
    assert_eq!(out["summary"], "Raised auto_merge to 0.97.");
    {
        let seen = mock.lock().unwrap();
        let (system, user) = system_and_user(&seen.bodies[1]);
        assert!(system.contains("COMPLETE updated YAML document"));
        assert!(user.contains("crm_id") && user.contains("raise auto_merge to 0.97"));
        assert_eq!(seen.bodies[1]["output_config"]["effort"], "medium");
        assert_eq!(seen.bodies[1]["max_tokens"], 16_384);
    }
    let (status, out) = call(&router, req("POST", &draft, &admin, &ask)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["drafted"], false, "unchanged is an answer, not a draft");
    assert_eq!(out["yaml"], Value::Null);
    assert_eq!(out["summary"], "Which threshold did you mean?");
    let (status, out) = call(&router, req("POST", &draft, &admin, &ask)).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{out}");
    assert!(
        out["detail"].as_str().unwrap().contains("does not load"),
        "{out}"
    );
    let (status, out) = call(&router, req("POST", &draft, &admin, &ask)).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{out}");
    assert!(
        out["detail"]
            .as_str()
            .unwrap()
            .contains("missing tenant, sources"),
        "{out}"
    );

    // Nothing was stored: the caller stores a draft it means to keep.
    let versions: i64 = client
        .query_one("SELECT count(*) FROM public.config_versions", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(versions, 1);

    // ── starter: attribute names in, matching blocks on them out ──────────
    let fragment = "blocking:\n  - { key_type: email_exact, expr: \"email\" }\ncomparisons:\n  email: { levels: [exact] }\nthresholds: { review_low: 0.6, auto_merge: 0.96 }\n";
    {
        let mut m = mock.lock().unwrap();
        m.answers.push_back(answered(
            &json!({ "yaml": fragment, "summary": "Block on email; compare it exactly." }),
        ));
        m.answers.push_back(answered(
            &json!({ "yaml": "sources: {}\nblocking: []\n", "summary": "Rewrote sources." }),
        ));
        m.answers.push_back(answered(
            &json!({ "yaml": "comparisons:\n  shoe_size: { levels: [exact] }\n", "summary": "x" }),
        ));
    }
    let (status, out) = call(&router, req("POST", &starter, &admin, &json!(null))).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["drafted"], true);
    assert_eq!(out["yaml"], fragment);
    {
        let seen = mock.lock().unwrap();
        let (system, user) = system_and_user(&seen.bodies[5]);
        assert!(
            system.contains("addr_city, addr_postal, addr_region, address_line, birth_date, email, family_name, given_name, phone."),
            "the mapped attribute names, sorted: {system}"
        );
        assert!(system.contains("person records"));
        assert!(
            !user.contains("email_address"),
            "no source column, no value: {user}"
        );
    }
    let (status, out) = call(&router, req("POST", &starter, &admin, &json!(null))).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{out}");
    assert!(
        out["detail"].as_str().unwrap().contains("also set sources"),
        "{out}"
    );
    let (status, out) = call(&router, req("POST", &starter, &admin, &json!(null))).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{out}");
    assert!(
        out["detail"].as_str().unwrap().contains("shoe_size"),
        "{out}"
    );

    // ── a refusal is an abstention: no explanation, metered as one ────────
    mock.lock().unwrap().answers.push_back(json!({
        "id": "msg_refused", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": [], "stop_reason": "refusal", "stop_details": null,
        "usage": { "input_tokens": 50, "output_tokens": 0 },
    }));
    let (status, out) = call(&router, req("POST", &explain, &viewer, &rule)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["explanation"], Value::Null);
    assert_eq!(out["abstention"], "refused");

    // ── one meter: every call under its purpose ────────────────────────────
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
            ("config_author".to_string(), 7, 0),
            ("config_explain".to_string(), 2, 1),
        ]
    );

    // ── AI off is a 409; an own-key org's key is the forwarded one ────────
    let set_ai = |body: Value| {
        let router = router.clone();
        let admin = admin.clone();
        async move {
            let (status, out) = call(
                &router,
                req("PUT", "/v1/orgs/acme/ai-settings", &admin, &body),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{out}");
        }
    };
    set_ai(json!({ "enabled": false })).await;
    let (status, out) = call(&router, req("POST", &explain, &viewer, &rule)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(out["detail"].as_str().unwrap().contains("switched off"));
    set_ai(json!({ "enabled": true, "own_key": true })).await;
    let (status, out) = call(&router, req("POST", &explain, &viewer, &rule)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{out}");
    assert!(
        out["detail"]
            .as_str()
            .unwrap()
            .contains("its own model key")
    );
    let calls_before = mock.lock().unwrap().bodies.len();
    mock.lock()
        .unwrap()
        .answers
        .push_back(answered(&json!({ "explanation": "Merges above 0.95." })));
    let mut keyed = req("POST", &explain, &viewer, &rule);
    keyed
        .headers_mut()
        .insert("x-er-ai-key", OWN_KEY.parse().unwrap());
    let (status, out) = call(&router, keyed).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let seen = mock.lock().unwrap();
    assert_eq!(seen.bodies.len(), calls_before + 1);
    assert_eq!(
        seen.keys.last().unwrap(),
        OWN_KEY,
        "never the deployment's key"
    );
}
