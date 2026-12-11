//! Workspace usage across the existing browser ledger and the Rust AI meter.

use std::collections::BTreeMap;

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Json, Router, routing::get};
use chrono::{Duration, SecondsFormat, Utc};
use serde::Serialize;

use super::{identity, not_found};
use crate::AppState;
use crate::web_session::{self, Refusal};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/orgs/{org}/usage", get(usage))
}

#[derive(Serialize)]
struct UsageRow {
    kind: String,
    unit: String,
    units: f64,
    events: i64,
}

#[derive(Serialize)]
struct UsageView {
    days: i64,
    since: String,
    rows: Vec<UsageRow>,
}

fn days(raw: Option<&str>) -> Result<i64, Refusal> {
    let args: Vec<(String, String)> =
        serde_urlencoded::from_str(raw.unwrap_or_default()).unwrap_or_default();
    let Some((_, value)) = args.iter().find(|(name, _)| name == "days") else {
        return Ok(30);
    };
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|days| (1.0..=366.0).contains(days) && days.fract() == 0.0)
        .map(|days| days as i64)
        .ok_or_else(|| {
            Refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation",
                "days must be an integer from 1 to 366".into(),
            )
        })
}

fn historical_kind(kind: &str) -> &str {
    match kind {
        "ai_schema_map" => "source_analysis",
        "ai_adjudicate" => "review_adjudicate",
        "ai_config_author" => "config_author",
        "ai_config_explain" => "config_explain",
        "ai_enrich" => "enrich",
        "ai_profile_narrative" => "profile_narrative",
        other => other,
    }
}

async fn usage(
    State(state): State<AppState>,
    Path(org): Path<String>,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
) -> Result<Json<UsageView>, Refusal> {
    identity(&state, &headers)
        .await?
        .tenant_principal(&org, &headers)?;
    let days = days(raw.as_deref())?;
    let since = Utc::now() - Duration::days(days);
    let since_text = since.to_rfc3339_opts(SecondsFormat::Millis, true);
    let client = web_session::store(&state).await?;
    let id = er_entities::org::read::by_name(&*client, &org)
        .await?
        .into_iter()
        .next()
        .filter(|row| row.state != "purging")
        .ok_or_else(not_found)?
        .id;
    let (legacy, rust) = tokio::try_join!(
        er_entities::erweb::usage_events::read::for_workspace(&*client, &org, since),
        er_entities::ai_usage_record::read::since(&*client, &id, &since_text),
    )?;
    let mut totals = BTreeMap::<(String, String), (f64, i64)>::new();
    for row in legacy {
        let entry = totals
            .entry((historical_kind(&row.kind).to_owned(), row.unit))
            .or_default();
        entry.0 += row.units.unwrap_or_default();
        entry.1 += row.events.unwrap_or_default();
    }
    for row in rust {
        let entry = totals.entry((row.purpose, "tokens".into())).or_default();
        entry.0 += row.tokens.unwrap_or_default() as f64;
        entry.1 += row.calls.unwrap_or_default();
    }
    let mut rows: Vec<_> = totals
        .into_iter()
        .map(|((kind, unit), (units, events))| UsageRow {
            kind,
            unit,
            units,
            events,
        })
        .collect();
    rows.sort_by(|a, b| b.units.total_cmp(&a.units));
    Ok(Json(UsageView {
        days,
        since: since_text,
        rows,
    }))
}
