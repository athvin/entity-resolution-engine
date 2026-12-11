//! Read-only dataset tools. Each operation receives the verified workspace scope.

use arrow::ipc::reader::StreamReader;
use arrow::json::{ArrayWriter, WriterBuilder};
use axum::body::to_bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::{
    AppState, GoldenRecordsListQuery, ImportsRecentQuery, ListJobsQuery, Principal,
    ReviewsListQuery, Role, SnapshotQuery,
};

const MAX_READ_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn declarations() -> Vec<Value> {
    vec![
        tool(
            "get_metrics",
            "Current corpus counts and snapshot.",
            json!({}),
            &[],
        ),
        tool(
            "list_runs",
            "Recent pipeline runs, newest first.",
            json!({}),
            &[],
        ),
        tool(
            "list_jobs",
            "Recent jobs with states and failure classes.",
            json!({"limit":{"type":"integer","minimum":1,"maximum":50}}),
            &[],
        ),
        tool(
            "search_golden_records",
            "Search name or email in up to 20 golden records.",
            json!({"q":{"type":"string"}}),
            &["q"],
        ),
        tool(
            "get_entity",
            "Golden values, member records, lineage and events for one entity.",
            json!({"entity_id":{"type":"string"}}),
            &["entity_id"],
        ),
        tool(
            "list_open_reviews",
            "Open review pairs with probability and reason, up to 50.",
            json!({}),
            &[],
        ),
        tool(
            "get_import_receipts",
            "Recent delivery counts per source, newest first.",
            json!({"source":{"type":"string"}}),
            &[],
        ),
        tool(
            "list_config_versions",
            "Configuration version history, publish state and author.",
            json!({}),
            &[],
        ),
    ]
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    let mut input = json!({"type":"object","properties":properties,"additionalProperties":false});
    if !required.is_empty() {
        input["required"] = json!(required);
    }
    json!({"name":name,"description":description,"input_schema":input})
}

pub(super) async fn execute(
    state: &AppState,
    org: &str,
    dataset: &str,
    actor: &Principal,
    name: &str,
    input: &Value,
) -> Result<Value, &'static str> {
    // Access was resolved for this dataset at admission. Tools receive viewer
    // authority even when the person can confirm steward actions separately.
    let principal = Principal {
        actor: actor.actor.clone(),
        org: Some(org.to_owned()),
        role: Role::Viewer,
        trace_context: actor.trace_context.clone(),
    };
    let path = Path((org.to_owned(), dataset.to_owned()));
    let app_state = State(state.clone());
    let response = match name {
        "get_metrics" => crate::org_metrics(principal, app_state, path)
            .await
            .into_response(),
        "list_runs" => crate::runs_list(principal, app_state, path)
            .await
            .into_response(),
        "list_jobs" => {
            let limit = input["limit"].as_i64().unwrap_or(20).clamp(1, 50);
            crate::list_jobs(
                principal,
                app_state,
                path,
                Query(ListJobsQuery {
                    limit: Some(limit.to_string()),
                    state: None,
                }),
            )
            .await
        }
        "search_golden_records" => {
            let query = input["q"].as_str().unwrap_or_default();
            let response = crate::golden_records_list(
                principal,
                app_state,
                path,
                Query(GoldenRecordsListQuery {
                    limit: Some("20".into()),
                    q: Some(query.chars().take(500).collect()),
                    ..Default::default()
                }),
            )
            .await
            .into_response();
            return golden_page(response).await;
        }
        "get_entity" => {
            let id = input["entity_id"]
                .as_str()
                .filter(|id| !id.is_empty() && id.encode_utf16().count() <= 200)
                .ok_or("an entity ID is required")?;
            crate::golden_record_detail(
                principal,
                app_state,
                Path((org.to_owned(), dataset.to_owned(), id.to_owned())),
                Query(SnapshotQuery { snapshot: None }),
            )
            .await
            .into_response()
        }
        "list_open_reviews" => crate::reviews_list(
            principal,
            app_state,
            path,
            Query(ReviewsListQuery {
                limit: Some("50".into()),
                ..Default::default()
            }),
        )
        .await
        .into_response(),
        "get_import_receipts" => {
            let items = crate::recent_import_receipts(
                &principal,
                state,
                org,
                dataset,
                ImportsRecentQuery {
                    limit: Some("20".into()),
                    source: input["source"]
                        .as_str()
                        .filter(|source| !source.is_empty())
                        .map(str::to_owned),
                },
            )
            .await
            .map_err(|response| error_for(response.status()))?;
            return Ok(json!({"items":items}));
        }
        "list_config_versions" => crate::list_config_versions(principal, app_state, path)
            .await
            .into_response(),
        _ => return Err("unknown tool"),
    };
    if !response.status().is_success() {
        return Err(error_for(response.status()));
    }
    let body = to_bytes(response.into_body(), MAX_READ_BYTES)
        .await
        .map_err(|_| "tool result is too large")?;
    serde_json::from_slice(&body).map_err(|_| "could not read the tool result")
}

fn error_for(status: StatusCode) -> &'static str {
    match status {
        StatusCode::NOT_FOUND => "not found",
        StatusCode::FORBIDDEN => "access denied",
        StatusCode::SERVICE_UNAVAILABLE => "the dataset is unavailable",
        _ => "tool call failed",
    }
}

async fn golden_page(response: Response) -> Result<Value, &'static str> {
    if !response.status().is_success() {
        return Err(error_for(response.status()));
    }
    let snapshot = response
        .headers()
        .get("x-er-snapshot")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());
    let next_cursor = response
        .headers()
        .get("x-er-next-cursor")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = to_bytes(response.into_body(), MAX_READ_BYTES)
        .await
        .map_err(|_| "tool result is too large")?;
    let decode = |_| "could not read the golden records";
    let reader = StreamReader::try_new(body.as_ref(), None).map_err(decode)?;
    let mut writer: ArrayWriter<Vec<u8>> = WriterBuilder::new()
        .with_explicit_nulls(true)
        .build(Vec::new());
    for batch in reader {
        writer.write(&batch.map_err(decode)?).map_err(decode)?;
    }
    writer.finish().map_err(decode)?;
    let items: Value = serde_json::from_slice(&writer.into_inner())
        .map_err(|_| "could not read the golden records")?;
    Ok(json!({"items":items,"snapshot":snapshot,"nextCursor":next_cursor}))
}
