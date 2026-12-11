//! Cookie-authenticated streaming turns and confirmation-only proposals.

mod proposals;
mod tools;

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use er_ai::anthropic::Client;
use er_ai::streaming::{
    ChatRequest, CompletedRound, EventReader, RoundBuilder, RoundUpdate, StreamError,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::ai_settings::{AssistantAccess, assistant_access};
use super::{Workspace, require_same_origin};
use crate::web_session::{self, Refusal};
use crate::{AppState, Role, ai_review};

const MAX_ROUNDS: usize = 8;
pub(super) const USAGE_PURPOSE: &str = "ai_assistant";

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/orgs/{org}/datasets/{ds}/assistant", post(chat))
}

#[derive(Deserialize)]
struct ChatInput {
    messages: Vec<Turn>,
}

#[derive(Deserialize, Serialize)]
struct Turn {
    role: TurnRole,
    content: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum TurnRole {
    User,
    Assistant,
}

fn history(body: Result<Json<ChatInput>, JsonRejection>) -> Result<Vec<Value>, Refusal> {
    let invalid = || {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "messages[{role, content}] is required".into(),
        )
    };
    let Json(input) = body.map_err(|_| invalid())?;
    if !(1..=40).contains(&input.messages.len())
        || input
            .messages
            .iter()
            .any(|turn| !(1..=8000).contains(&turn.content.encode_utf16().count()))
    {
        return Err(invalid());
    }
    Ok(input.messages.into_iter().map(|turn| json!(turn)).collect())
}

async fn chat(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, dataset)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<ChatInput>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let access = assistant_access(
        &state,
        &org,
        &dataset,
        &headers,
        Role::Viewer,
        "the assistant is unavailable",
    )
    .await?;
    let history = history(body)?;
    let client = ai_review::client(&access.provider, &access.model).map_err(|_| {
        Refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "internal",
            "the assistant could not connect to its model".into(),
        )
    })?;
    let (sender, receiver) = mpsc::channel(8);
    tokio::spawn(async move {
        let conversation = Conversation {
            state,
            org,
            dataset,
            access,
            client,
            sender,
        };
        if let Err(error) = conversation.run(history).await {
            tracing::warn!(error = %error, "assistant model stream ended early");
            conversation
                .send(
                    "error",
                    json!({"message":"the assistant could not finish this response"}),
                )
                .await;
        }
    });
    let events = futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver
            .recv()
            .await
            .map(|event| (Ok::<_, Infallible>(event), receiver))
    });
    let mut response = Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    Ok(response)
}

struct Conversation {
    state: AppState,
    org: String,
    dataset: String,
    access: AssistantAccess,
    client: Client,
    sender: mpsc::Sender<Event>,
}

impl Conversation {
    async fn send(&self, event: &'static str, value: Value) -> bool {
        self.sender
            .send(Event::default().event(event).data(value.to_string()))
            .await
            .is_ok()
    }

    async fn run(&self, mut history: Vec<Value>) -> Result<(), StreamError> {
        let can_propose = proposals::allowed(self.access.principal.role);
        let mut tools = tools::declarations();
        if can_propose {
            tools.push(proposals::tool());
        }
        let system = format!(
            "You are the data assistant for workspace {}. Answer questions about runs, jobs, imports, config versions, reviews, and golden records. Ground claims in tool results from this conversation. Say when the tools cannot answer. Be concise and concrete. {}",
            self.org,
            if can_propose {
                proposals::instructions()
            } else {
                "You can read data. If asked to change it, explain where the person can make the change."
            }
        );
        for _ in 0..MAX_ROUNDS {
            let request = ChatRequest {
                system: &system,
                messages: &history,
                tools: &tools,
                max_tokens: 1500,
            };
            let mut stream = tokio::select! {
                () = self.sender.closed() => return Ok(()),
                result = self.client.stream(&request) => result?,
            };
            let Some(round) = self.read_round(stream.as_mut()).await? else {
                return Ok(());
            };
            self.meter(&round).await;
            if round.stop_reason.as_deref() != Some("tool_use")
                || round.tool_calls().next().is_none()
            {
                self.send("done", json!({"stop_reason":round.stop_reason}))
                    .await;
                return Ok(());
            }
            let Some(results) = self.use_tools(&round).await else {
                return Ok(());
            };
            history.push(json!({"role":"assistant","content":round.content}));
            history.push(json!({"role":"user","content":results}));
        }
        self.send("done", json!({"stop_reason":"tool_limit"})).await;
        Ok(())
    }

    async fn read_round(
        &self,
        stream: &mut dyn EventReader,
    ) -> Result<Option<CompletedRound>, StreamError> {
        let mut round = RoundBuilder::default();
        loop {
            let event = tokio::select! {
                () = self.sender.closed() => return Ok(None),
                event = stream.next_event() => event?,
            };
            let Some(event) = event else {
                return Err(StreamError::Interrupted);
            };
            match round.push(&event)? {
                RoundUpdate::Complete => return round.finish().map(Some),
                RoundUpdate::Text(delta) => {
                    if !self.send("text", json!({"delta":delta})).await {
                        return Ok(None);
                    }
                }
                RoundUpdate::None => {}
            }
        }
    }

    async fn use_tools(&self, round: &CompletedRound) -> Option<Vec<Value>> {
        let mut results = Vec::new();
        for call in round.tool_calls() {
            if !self
                .send("tool", json!({"name":call.name,"input":call.input}))
                .await
            {
                return None;
            }
            let result = if call.name == proposals::TOOL_NAME {
                let actions = proposals::parse(call.input, self.access.principal.role);
                if !actions.is_empty() && !self.send("actions", json!({"actions":actions})).await {
                    return None;
                }
                json!({"staged":actions.len(),"note":"Proposals require a separate confirmation."})
            } else {
                tokio::select! {
                    () = self.sender.closed() => return None,
                    result = tools::execute(&self.state, &self.org, &self.dataset, &self.access.principal, call.name, call.input) => {
                        result.unwrap_or_else(|message| json!({"error":message}))
                    }
                }
            };
            results.push(json!({"type":"tool_result","tool_use_id":call.id,"content":bounded_result(&result)}));
        }
        Some(results)
    }

    async fn meter(&self, round: &CompletedRound) {
        let Ok(client) = web_session::store(&self.state).await else {
            tracing::warn!("the assistant usage store is unavailable");
            return;
        };
        let model = match &self.access.provider {
            ai_review::Deployment::Anthropic { .. } => {
                round.model.as_deref().unwrap_or(&self.access.model)
            }
            ai_review::Deployment::Bedrock(_) => &self.access.model,
        };
        if let Err(error) = er_entities::ai_usage_record::create::record(
            &*client,
            &er_ids::new_v7(),
            &self.access.org_id,
            &self.access.dataset_id,
            &crate::source_analysis::request_id(),
            USAGE_PURPOSE,
            model,
            1,
            i64::from(round.stop_reason.as_deref() == Some("refusal")),
            i64::try_from(round.usage.input_tokens).unwrap_or(i64::MAX),
            i64::try_from(round.usage.output_tokens).unwrap_or(i64::MAX),
        )
        .await
        {
            tracing::warn!(
                sqlstate = error.code().map(tokio_postgres::error::SqlState::code),
                "recording assistant usage failed"
            );
        }
    }
}

fn bounded_result(value: &Value) -> String {
    let mut result = value.to_string();
    let mut units = 0;
    for (index, character) in result.char_indices() {
        units += character.len_utf16();
        if units > 40_000 {
            result.truncate(index);
            break;
        }
    }
    result
}
