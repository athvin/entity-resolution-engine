//! Build the browser's bounded segment CSV from one pinned golden snapshot.

use std::collections::HashMap;

use arrow::record_batch::RecordBatch;
use arrow::util::display::{ArrayFormatter, FormatOptions};
use axum::extract::{Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use er_config::EntityType;
use er_entities::execution::Executor;
use serde::Deserialize;
use serde_json::Value;

use super::{Workspace, browser_read, identity, not_found, require_same_origin};
use crate::web_session::Refusal;
use crate::{AppState, Role, TAGGINGS_CAP, exports, pg, read};

const FIELDS: [&str; 12] = [
    "id",
    "given_name",
    "family_name",
    "email",
    "phone_e164",
    "addr_number",
    "addr_street",
    "addr_unit",
    "addr_city",
    "addr_region",
    "addr_postal",
    "birth_date",
];
const PAGE_SIZE: i64 = 200;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/orgs/{org}/datasets/{ds}/segments/export",
        post(export_segment),
    )
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Requirement {
    #[default]
    Any,
    Email,
    Phone,
    Postal,
}

impl Requirement {
    fn field(self) -> Option<&'static str> {
        match self {
            Self::Any => None,
            Self::Email => Some("email"),
            Self::Phone => Some("phone_e164"),
            Self::Postal => Some("addr_postal"),
        }
    }

    fn summary(self, kept: i64, skipped: i64) -> String {
        let field = match self {
            Self::Any => return format!("{kept} rows"),
            Self::Email => "an email",
            Self::Phone => "a phone",
            Self::Postal => "a postal code",
        };
        if skipped == 0 {
            format!("{kept} rows, all with {field}")
        } else {
            format!("{kept} rows with {field}; {skipped} skipped for having none")
        }
    }
}

#[derive(Deserialize)]
#[serde(default)]
struct SegmentRequest {
    q: String,
    limit: f64,
    #[serde(rename = "require")]
    requirement: Requirement,
}

impl Default for SegmentRequest {
    fn default() -> Self {
        Self {
            q: String::new(),
            limit: 1_000.0,
            requirement: Requirement::Any,
        }
    }
}

fn invalid_request() -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        "q and limit are required".into(),
    )
}

fn lake_unavailable() -> Refusal {
    Refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "lake_unavailable",
        "the lake is unavailable".into(),
    )
}

async fn export_segment(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let principal = identity(&state, &headers)
        .await?
        .tenant_principal(&org, &headers)?;
    if !crate::valid_org_name(&ds) {
        return Err(not_found());
    }
    if let Err(error) = crate::guard(&principal, &org, Role::Viewer) {
        return browser_read(error.into_response());
    }
    let Json(body) = body.map_err(|_| invalid_request())?;
    if !body.is_object() {
        return Err(invalid_request());
    }
    let request: SegmentRequest = serde_json::from_value(body).map_err(|_| invalid_request())?;
    if request.q.encode_utf16().count() > 200
        || !(1.0..=10_000.0).contains(&request.limit)
        || request.limit.fract() != 0.0
    {
        return Err(invalid_request());
    }
    let dataset = match crate::dataset_for_lake(&state, &org, &ds).await {
        Ok(dataset) => dataset,
        Err(response) => return browser_read(*response),
    };
    let Some(dsn) = &state.dsn else {
        return Err(lake_unavailable());
    };
    let client = match crate::connect_pg(dsn).await {
        Ok(client) => client,
        Err(response) => return browser_read(*response),
    };
    let (vocabulary, mut taggings) = match tokio::try_join!(
        pg::list_tags(&client, &dataset.org_id),
        pg::taggings_for_dataset(&client, &dataset.id, "entity", TAGGINGS_CAP as i64 + 1),
    ) {
        Ok(labels) => labels,
        Err(error) => return browser_read(crate::pg_err(error)),
    };
    let truncated = taggings.len() > TAGGINGS_CAP;
    taggings.truncate(TAGGINGS_CAP);
    let tags = vocabulary
        .into_iter()
        .map(|tag| (tag.id, tag.name))
        .collect::<HashMap<_, _>>();
    let mut labels: HashMap<String, Vec<String>> = HashMap::new();
    for tagging in taggings {
        if let Some(name) = tags.get(&tagging.tag_id) {
            labels
                .entry(tagging.subject_id)
                .or_default()
                .push(name.clone());
        }
    }
    let segment = Segment {
        request,
        labels,
        truncated,
    };

    let output = if let Some(config) = state.duckfleet_reads {
        let config = config.map_err(|_| lake_unavailable())?;
        crate::lake_reads::run(move || {
            let mut session = config
                .open(&dataset.org_id, &dataset.id)
                .map_err(|_| lake_unavailable())?;
            let result = crate::duckfleet_reads::page_start(&session, None)
                .map_err(|_| lake_unavailable())
                .and_then(|(snapshot, _)| segment.csv(&session, &dataset, snapshot));
            if let Err(error) = session.close() {
                tracing::error!(error = %error, "remote lake read cleanup failed");
                return Err(lake_unavailable());
            }
            result
        })
        .await
        .map_err(|_| lake_unavailable())??
    } else {
        match crate::with_dataset_lake(dataset, move |session, dataset| {
            let (snapshot, _) = read::page_start(session, None).map_err(|_| lake_unavailable())?;
            segment.csv(session.connection(), dataset, snapshot)
        })
        .await
        {
            Ok(output) => output?,
            Err(response) => return browser_read(*response),
        }
    };
    let filename = format!("segment-{org}");
    let filename = &filename[..filename.len().min(100)];
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}.csv\""),
            ),
            (
                header::HeaderName::from_static("x-snapshot"),
                output.snapshot.to_string(),
            ),
            (
                header::HeaderName::from_static("x-export-summary"),
                output.summary,
            ),
            (
                header::HeaderName::from_static("x-export-skipped"),
                output.skipped.to_string(),
            ),
        ],
        output.body,
    )
        .into_response())
}

struct Segment {
    request: SegmentRequest,
    labels: HashMap<String, Vec<String>>,
    truncated: bool,
}

struct Download {
    body: String,
    summary: String,
    snapshot: i64,
    skipped: i64,
}

impl Segment {
    fn csv<E: Executor>(
        self,
        executor: &E,
        dataset: &pg::DatasetDetail,
        snapshot: i64,
    ) -> Result<Download, Refusal> {
        let entity_type = if dataset.entity_type == "account" {
            EntityType::Account
        } else {
            EntityType::Person
        };
        let limit = self.request.limit as i64;
        let max_pages = (limit + PAGE_SIZE - 1) / PAGE_SIZE + 25;
        let mut after = None;
        let mut body = FIELDS.join(",");
        body.push_str(",tags\n");
        let mut kept = 0;
        let mut skipped = 0;
        for _ in 0..max_pages {
            let page = read::golden_arrow_page_with_executor(
                executor,
                entity_type,
                snapshot,
                Some(&self.request.q),
                after.as_deref(),
                PAGE_SIZE.min(limit - kept),
            )
            .map_err(|_| lake_unavailable())?;
            for batch in page.batches {
                let (included, omitted) = self.append_rows(&batch, &mut body)?;
                kept += included;
                skipped += omitted;
            }
            let Some(cursor) = page.next_cursor else {
                break;
            };
            if kept >= limit {
                break;
            }
            after = Some(
                read::decode_cursor(&cursor)
                    .ok_or_else(lake_unavailable)?
                    .key,
            );
        }
        let mut summary = self.request.requirement.summary(kept, skipped);
        if self.truncated {
            summary.push_str("; tags incomplete (taggings cap reached)");
        }
        Ok(Download {
            body,
            summary,
            snapshot,
            skipped,
        })
    }

    fn append_rows(&self, batch: &RecordBatch, out: &mut String) -> Result<(i64, i64), Refusal> {
        let options = FormatOptions::default();
        let fields = FIELDS
            .iter()
            .map(|name| {
                batch
                    .column_by_name(name)
                    .map(|column| ArrayFormatter::try_new(column.as_ref(), &options))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| lake_unavailable())?;
        let required = self
            .request
            .requirement
            .field()
            .and_then(|name| FIELDS.iter().position(|field| *field == name));
        let mut kept = 0;
        let mut skipped = 0;
        for row in 0..batch.num_rows() {
            let cells = fields
                .iter()
                .map(|formatter| {
                    formatter.as_ref().map_or_else(
                        || Ok(String::new()),
                        |column| column.value(row).try_to_string(),
                    )
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| lake_unavailable())?;
            if required.is_some_and(|index| trim_field(&cells[index]).is_empty()) {
                skipped += 1;
                continue;
            }
            let tags = self
                .labels
                .get(&cells[0])
                .map_or_else(String::new, |labels| labels.join(";"));
            for cell in cells {
                out.push_str(&csv_field(&cell));
                out.push(',');
            }
            out.push_str(&csv_field(&tags));
            out.push('\n');
            kept += 1;
        }
        Ok((kept, skipped))
    }
}

fn trim_field(s: &str) -> &str {
    // Match String.trim() in the previous export: include the byte order mark
    // and exclude NEL, which ECMAScript does not treat as whitespace.
    s.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

fn finite_number(value: &str) -> bool {
    let value = trim_field(value);
    for (prefixes, radix) in [(["0x", "0X"], 16), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = prefixes
            .iter()
            .find_map(|prefix| value.strip_prefix(*prefix))
        {
            return !digits.is_empty()
                && digits
                    .chars()
                    .try_fold(0.0, |n, digit| {
                        let next = n * f64::from(radix) + f64::from(digit.to_digit(radix)?);
                        next.is_finite().then_some(next)
                    })
                    .is_some();
        }
    }
    value.parse::<f64>().is_ok_and(f64::is_finite)
}

pub(super) fn csv_field(value: &str) -> String {
    if value.starts_with(['=', '+', '-', '@', '\t', '\r']) && !finite_number(value) {
        exports::csv_field(&format!("'{value}"))
    } else {
        exports::csv_field(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreadsheet_cells_keep_plain_numbers_and_quote_text() {
        assert_eq!(csv_field("+15550100"), "+15550100");
        assert_eq!(csv_field("\t0x20"), "\t0x20");
        assert_eq!(csv_field("=1+1"), "'=1+1");
        assert_eq!(csv_field("-1e999"), "'-1e999");
        assert_eq!(
            csv_field("a, \"quoted\" field"),
            "\"a, \"\"quoted\"\" field\""
        );
        assert_eq!(trim_field("\u{feff}\u{a0}\t "), "");
        assert_eq!(trim_field("\u{85}"), "\u{85}");
    }
}
