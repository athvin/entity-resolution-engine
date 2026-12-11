//! Signed browser reads over the shared dataset results.

use std::collections::HashMap;

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Router, routing::get};

use super::{browser_read, dataset_principal, operation_response};
use crate::web_session::Refusal;
use crate::{AppState, DuplicatesListQuery, GoldenRecordsListQuery, SnapshotQuery};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/orgs/{org}/datasets/{ds}/golden-records", get(golden))
        .route(
            "/api/orgs/{org}/datasets/{ds}/golden-records/{entity_id}",
            get(golden_detail),
        )
        .route("/api/orgs/{org}/datasets/{ds}/duplicates", get(duplicates))
        .route("/api/orgs/{org}/datasets/{ds}/records", get(records))
        .route(
            "/api/orgs/{org}/datasets/{ds}/entities/{entity_id}/links",
            get(links),
        )
}

// The previous browser routes selected the first occurrence of each scalar
// query parameter. The two list routes pin pages through the cursor.
fn first_values(RawQuery(raw): RawQuery) -> HashMap<String, String> {
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or_default()).unwrap_or_default();
    let mut result = HashMap::new();
    for (name, value) in pairs {
        result.entry(name).or_insert(value);
    }
    result
}

async fn golden(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let mut values = first_values(query);
    let query = GoldenRecordsListQuery {
        cursor: values.remove("cursor"),
        limit: values.remove("limit"),
        q: values.remove("q"),
        snapshot: None,
    };
    operation_response(
        crate::golden_records_list(principal, state, path, Query(query))
            .await
            .into_response(),
    )
    .await
}

async fn duplicates(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let mut values = first_values(query);
    let query = DuplicatesListQuery {
        cursor: values.remove("cursor"),
        snapshot: None,
        exclude_tag: values.remove("exclude_tag"),
        limit: values.remove("limit"),
        matched_by: values.remove("matched_by"),
        matched_on: values.remove("matched_on"),
        max_confidence: values.remove("max_confidence"),
        max_members: values.remove("max_members"),
        member: values.remove("member"),
        min_confidence: values.remove("min_confidence"),
        min_members: values.remove("min_members"),
        tag: values.remove("tag"),
        verified: values.remove("verified"),
    };
    operation_response(
        crate::duplicates_list(principal, state, path, Query(query))
            .await
            .into_response(),
    )
    .await
}

fn snapshot(query: RawQuery) -> Result<Option<i64>, Refusal> {
    let Some(raw) = first_values(query).remove("snapshot") else {
        return Ok(None);
    };
    // The browser accepted whole numeric strings such as "12.0" as well as
    // integers. Resolve them to the lake's signed 64-bit snapshot identifier.
    let raw = raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let radix = |digits: &str, radix| {
        if digits.starts_with(['+', '-']) {
            return None;
        }
        i64::from_str_radix(digits, radix).ok()
    };
    let snapshot = match raw.as_bytes() {
        [] => Some(0),
        [b'0', b'x' | b'X', ..] => radix(&raw[2..], 16),
        [b'0', b'o' | b'O', ..] => radix(&raw[2..], 8),
        [b'0', b'b' | b'B', ..] => radix(&raw[2..], 2),
        _ => raw.parse().ok().or_else(|| {
            let number = raw.parse::<f64>().ok()?;
            if number.fract() == 0.0 {
                number.to_string().parse().ok()
            } else {
                None
            }
        }),
    };
    snapshot
        .filter(|&version| version >= 0)
        .map(Some)
        .ok_or_else(|| {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "snapshot must be a non-negative integer".into(),
            )
        })
}

async fn golden_detail(
    state: State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let dataset = (org, ds);
    let principal = dataset_principal(&state, &dataset, &headers).await?;
    let query = SnapshotQuery {
        snapshot: snapshot(query)?,
    };
    browser_read(
        crate::golden_record_detail(
            principal,
            state,
            Path((dataset.0, dataset.1, entity_id)),
            Query(query),
        )
        .await
        .into_response(),
    )
}

async fn records(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    browser_read(
        crate::records_by_key(principal, state, path, query)
            .await
            .into_response(),
    )
}

async fn links(
    state: State<AppState>,
    Path((org, ds, entity_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let dataset = (org, ds);
    let principal = dataset_principal(&state, &dataset, &headers).await?;
    browser_read(
        crate::entity_links(principal, state, Path((dataset.0, dataset.1, entity_id)))
            .await
            .into_response(),
    )
}
