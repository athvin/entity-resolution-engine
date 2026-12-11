//! Exercise streaming, tool scope and usage with an isolated PostgreSQL workspace.

use std::fmt::Write as _;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use er_server::{AppState, browser_api, pg};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tower::ServiceExt;

use crate::common;

const ORIGIN: &str = "https://example.test";
const CHAT: &str = "/api/orgs/alpha/datasets/default/assistant";
const USAGE: &str = "/api/orgs/alpha/usage";

type Calls = Arc<Mutex<Vec<(bool, bool)>>>;

fn event(stream: &mut String, value: &Value) {
    let name = value["type"].as_str().unwrap();
    write!(stream, "event: {name}\ndata: {value}\n\n").unwrap();
}

fn tool_call(events: &mut String, index: usize, id: &str, name: &str, input: &Value) {
    event(
        events,
        &json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}),
    );
    let input = input.to_string();
    let (first, second) = input.split_at(input.len() / 2);
    for part in [first, second] {
        event(
            events,
            &json!({"type":"content_block_delta","index":index,"delta":{"type":"input_json_delta","partial_json":part}}),
        );
    }
    event(events, &json!({"type":"content_block_stop","index":index}));
}

fn text_block(events: &mut String, text: &str) {
    event(
        events,
        &json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
    );
    event(
        events,
        &json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}),
    );
    event(events, &json!({"type":"content_block_stop","index":0}));
}

async fn provider(State(calls): State<Calls>, Json(body): Json<Value>) -> Response {
    assert_eq!(body["max_tokens"], 1500);
    assert_eq!(body["stream"], true);
    let last = &body["messages"].as_array().unwrap().last().unwrap()["content"];
    let proposing = body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|tool| tool["name"] == "propose_actions");
    let followup = last.is_array();
    calls.lock().await.push((proposing, followup));
    let mut stream = String::new();
    let input = if followup { 30 } else { 20 };
    event(
        &mut stream,
        &json!({"type":"message_start","message":{"model":"fixture-model","usage":{"input_tokens":input,"output_tokens":0}}}),
    );
    if last == "interrupt" {
        text_block(&mut stream, "partial answer");
        event(
            &mut stream,
            &json!({"type":"error","error":{"type":"overloaded_error"}}),
        );
        return ([(header::CONTENT_TYPE, "text/event-stream")], stream).into_response();
    }
    let (reason, output) = if followup {
        assert_eq!(last[0]["tool_use_id"], "read-result");
        assert_eq!(last[0]["content"], "[]");
        assert_eq!(last[1]["tool_use_id"], "proposal-result");
        let proposal: Value = serde_json::from_str(last[1]["content"].as_str().unwrap()).unwrap();
        assert_eq!(proposal["staged"], usize::from(proposing));
        text_block(&mut stream, "Fixture configuration history is empty.");
        ("end_turn", 8)
    } else {
        tool_call(
            &mut stream,
            0,
            "read-result",
            "list_config_versions",
            &json!({}),
        );
        tool_call(
            &mut stream,
            1,
            "proposal-result",
            "propose_actions",
            &json!({"actions":[{"kind":"protect_record","subject":"fixture-one","rationale":"fixture proposal"},{"kind":"resolve_review","subject":"fixture-invalid"}]}),
        );
        ("tool_use", 5)
    };
    event(
        &mut stream,
        &json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"output_tokens":output}}),
    );
    event(&mut stream, &json!({"type":"message_stop"}));
    ([(header::CONTENT_TYPE, "text/event-stream")], stream).into_response()
}

async fn request(
    router: &Router,
    method: Method,
    uri: &str,
    session: Option<&str>,
    question: &str,
) -> (StatusCode, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, ORIGIN);
    if let Some(cookie) = session {
        request = request.header(header::COOKIE, format!("er_session={cookie}"));
    }
    let response = router
        .clone()
        .oneshot(
            request
                .body(Body::from(
                    json!({"messages":[{"role":"user","content":question}]}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

fn events(body: &str) -> Vec<(&str, Value)> {
    body.split("\n\n")
        .filter_map(|frame| {
            let (name, data) = frame.split_once('\n')?;
            Some((
                name.strip_prefix("event: ")?,
                serde_json::from_str(data.strip_prefix("data: ")?).unwrap(),
            ))
        })
        .collect()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn assistant_reads_with_viewer_scope_and_meters_full_rounds_once() {
    let Some(db) = common::fresh_db("browser_assistant").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute(
        "INSERT INTO public.orgs (id,name,config_path) VALUES ('alpha-id','alpha','/fixture/alpha'),('beta-id','beta','/fixture/beta');
         INSERT INTO public.datasets (id,org_id,name,config_path) VALUES ('dataset-a','alpha-id','default','/fixture/alpha'),('dataset-b','beta-id','default','/fixture/beta');
         INSERT INTO erweb.users (id,email,display_name) VALUES ('steward','steward@example.test','Steward'),('viewer','viewer@example.test','Viewer');
         INSERT INTO erweb.org_members (user_id,org,role) VALUES ('steward','alpha','steward'),('viewer','alpha','viewer');
         INSERT INTO erweb.usage_events (id,org,kind,unit,units) VALUES
           ('legacy-assistant','alpha','ai_assistant','tokens',7),
           ('legacy-mapping','alpha','ai_schema_map','tokens',4),
           ('other-workspace','beta','ai_assistant','tokens',999);"
    ).await.unwrap();
    for user in ["steward", "viewer"] {
        client.execute("INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",&[&user,&pg::hash_secret(user)]).await.unwrap();
    }
    let calls = Calls::default();
    let listen = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model_url = format!("http://{}", listen.local_addr().unwrap());
    let model = Router::new()
        .route("/v1/messages", post(provider))
        .with_state(calls.clone());
    let server = tokio::spawn(async move { axum::serve(listen, model).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("index.html"),
        "<main>Workspace</main>",
    )
    .unwrap();
    let state =
        AppState::with_pg("fixture-operator".into(), db.dsn().to_owned()).with_web_ai(|key| {
            match key {
                "ANTHROPIC_API_KEY" => Some("fixture-model-key".into()),
                "ANTHROPIC_BASE_URL" => Some(model_url.clone()),
                "ERWEB_ASSISTANT_MODEL" => Some("fixture-model".into()),
                _ => None,
            }
        });
    let router = browser_api::app(
        state,
        directory.path(),
        browser_api::BrowserConfig {
            asset_dir: None,
            origin: ORIGIN.into(),
            insecure_cookies: false,
            tours: false,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap();
    assert_eq!(
        request(&router, Method::POST, CHAT, None, "read").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &CHAT.replace("alpha", "beta"),
            Some("viewer"),
            "read"
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &CHAT.replace("default", "missing"),
            Some("viewer"),
            "read"
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert!(calls.lock().await.is_empty());
    for actor in ["viewer", "steward"] {
        let result = request(&router, Method::POST, CHAT, Some(actor), "read").await;
        assert_eq!(result.0, StatusCode::OK);
        let result = events(&result.1);
        assert_eq!(result.iter().filter(|(name, _)| *name == "tool").count(), 2);
        let proposals = result.iter().find(|(name, _)| *name == "actions");
        assert_eq!(proposals.is_some(), actor == "steward");
        if let Some((_, body)) = proposals {
            assert_eq!(
                body["actions"],
                json!([{"kind":"protect_record","subject":"fixture-one","rationale":"fixture proposal"}])
            );
        }
        assert_eq!(
            result[result.len() - 2],
            (
                "text",
                json!({"delta":"Fixture configuration history is empty."})
            )
        );
        assert_eq!(
            result.last(),
            Some(&("done", json!({"stop_reason":"end_turn"})))
        );
    }
    assert_eq!(
        &*calls.lock().await,
        &[(false, false), (false, true), (true, false), (true, true)]
    );
    let dropped = request(&router, Method::POST, CHAT, Some("steward"), "interrupt").await;
    assert_eq!(
        events(&dropped.1)
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>(),
        vec!["text", "error"]
    );
    let usage = request(&router, Method::GET, USAGE, Some("viewer"), "").await;
    assert_eq!(usage.0, StatusCode::OK);
    let usage: Value = serde_json::from_str(&usage.1).unwrap();
    assert_eq!(usage["rows"][0]["kind"], "ai_assistant");
    assert_eq!(usage["rows"][0]["units"].as_f64(), Some(133.0));
    assert_eq!(usage["rows"][0]["events"], 5);
    assert_eq!(usage["rows"][1]["kind"], "source_analysis");
    let meter: i64 = client.query_one("SELECT COUNT(*) FROM public.ai_usage_records WHERE purpose='ai_assistant' AND dataset_id='dataset-a'",&[]).await.unwrap().get(0);
    assert_eq!(meter, 4);
    server.abort();
}
