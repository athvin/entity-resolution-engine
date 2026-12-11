//! Signed browser reads over the shared dataset results.

use std::collections::HashMap;

use axum::extract::{Extension, Path, Query, RawQuery, State, rejection::JsonRejection};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{
    Json, Router,
    routing::{delete, get, post},
};
use er_config::EntityType;
use serde_json::json;

use super::segment_export::csv_field;
use super::{
    Workspace, browser_read, dataset_access, dataset_principal, identity, operation_response,
    require_same_origin,
};
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{
    AppState, DuplicatesListQuery, EntityLinkIn, GoldenRecordsListQuery, MatchPreviewQuery,
    MatchScoresListQuery, MergePlansQuery, Role, SnapshotQuery, TagsIndexQuery,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/orgs/{org}/tags", get(tags))
        .route("/api/orgs/{org}/datasets/{ds}/golden-records", get(golden))
        .route(
            "/api/orgs/{org}/datasets/{ds}/golden-records/{entity_id}",
            get(golden_detail),
        )
        .route("/api/orgs/{org}/datasets/{ds}/duplicates", get(duplicates))
        .route(
            "/api/orgs/{org}/datasets/{ds}/distributions",
            get(distributions),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/match-scores",
            get(match_scores),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/match-preview",
            get(match_preview),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/merge-plans",
            get(merge_plans),
        )
        .route("/api/orgs/{org}/datasets/{ds}/records", get(records))
        .route(
            "/api/orgs/{org}/datasets/{ds}/entities/{entity_id}/links",
            get(links),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/entity-links",
            post(create_link),
        )
        .route(
            "/api/orgs/{org}/datasets/{ds}/entity-links/{link_id}",
            delete(delete_link),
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

async fn tags(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = identity(&state, &headers)
        .await?
        .tenant_principal(&org, &headers)?;
    let mut values = first_values(query);
    let query = TagsIndexQuery {
        subject_id: values.remove("subject_id"),
        subject_type: values.remove("subject_type"),
    };
    match crate::tag_list(&principal, &state, &org, query).await {
        Ok(list) => Ok(Json(list.tags).into_response()),
        Err(response) => operation_response(*response).await,
    }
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

async fn distributions(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let query = SnapshotQuery {
        snapshot: snapshot(query)?,
    };
    browser_read(
        crate::distributions(principal, state, path, Query(query))
            .await
            .into_response(),
    )
}

async fn match_scores(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let mut values = first_values(query);
    let query = MatchScoresListQuery {
        band_high: values.remove("band_high"),
        band_low: values.remove("band_low"),
        cursor: values.remove("cursor"),
        limit: values.remove("limit"),
    };
    operation_response(
        crate::match_scores_list(principal, state, path, Query(query))
            .await
            .into_response(),
    )
    .await
}

async fn match_preview(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let query = MatchPreviewQuery {
        limit: first_values(query).remove("limit"),
    };
    operation_response(
        crate::match_preview(principal, state, path, Query(query))
            .await
            .into_response(),
    )
    .await
}

async fn merge_plans(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
    query: RawQuery,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    let Path((org, ds)) = path;
    let mut values = first_values(query);
    let policy = values
        .remove("policy")
        .unwrap_or_else(|| er_golden::DEFAULT_MASTER_ELECTION_POLICY.into());
    if !er_golden::MASTER_ELECTION_POLICIES.contains(&policy.as_str()) {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            format!("unknown master-election policy {policy}"),
        ));
    }
    let format = values.remove("format").unwrap_or_else(|| "csv".into());
    if !matches!(format.as_str(), "csv" | "json") {
        return Err(Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "format must be csv or json".into(),
        ));
    }
    let params = MergePlansQuery {
        policy: None,
        format: None,
        since: values.remove("since").filter(|value| !value.is_empty()),
        limit: None,
    };
    let (entity_type, items) =
        match crate::load_merge_plans(&principal, &state, &org, &ds, &policy, &params).await {
            Ok(report) => report,
            Err(response) => return operation_response(*response).await,
        };
    if format == "json" {
        return Ok(
            Json(json!({ "items": items, "policy": policy, "entity_type": entity_type }))
                .into_response(),
        );
    }
    let mut stem = format!("pre-merge-{org}-{policy}");
    stem.truncate(100);
    let disposition = format!("attachment; filename=\"{stem}.csv\"");
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        pre_merge_csv(&items, entity_type),
    )
        .into_response())
}

fn pre_merge_csv(items: &[crate::read::MergePlan], entity_type: EntityType) -> String {
    let mut csv = String::from("entity_id,master_key,member_count,member_records,");
    csv.push_str(crate::read::merge_plan_preview_columns(entity_type));
    csv.push('\n');
    for item in items {
        let member_count = item.member_count.map_or_else(
            || item.member_records.len().to_string(),
            |count| count.to_string(),
        );
        let member_records = item.member_records.join(";");
        let master_key = item
            .master_key
            .as_deref()
            .or(item.master_record_key.as_deref())
            .unwrap_or_default();
        let fields = [
            item.entity_id.as_str(),
            master_key,
            member_count.as_str(),
            member_records.as_str(),
        ];
        csv.push_str(
            &fields
                .into_iter()
                .chain(item.preview_cells(entity_type))
                .map(csv_field)
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push('\n');
    }
    csv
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

async fn create_link(
    State(state): State<AppState>,
    Extension(workspace): Extension<Workspace>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<EntityLinkIn>, JsonRejection>,
) -> Result<Response, Refusal> {
    require_same_origin(&workspace, &headers)?;
    let (actor, principal) = dataset_access(&state, &dataset, &headers).await?;
    if let Err(error) = crate::guard(&principal, &dataset.0, Role::Steward) {
        return browser_read(error.into_response());
    }
    let Json(body) = body.map_err(|_| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            "parent_entity_id, child_entity_id and kind are required".into(),
        )
    })?;
    let audit = ImpersonatedMutation::for_dataset_post(
        &actor.actor,
        &dataset.0,
        &dataset.1,
        "/entity-links",
        &headers,
    );
    let response =
        crate::create_entity_link_with_audit(principal, state, dataset, body, audit.as_ref()).await;
    link_response(response, audit.as_ref()).await
}

async fn delete_link(
    State(state): State<AppState>,
    Extension(workspace): Extension<Workspace>,
    Path((org, ds, link_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    require_same_origin(&workspace, &headers)?;
    let dataset = (org, ds);
    let (actor, principal) = dataset_access(&state, &dataset, &headers).await?;
    let audit = ImpersonatedMutation::for_workspace(
        &actor.actor,
        &dataset.0,
        Method::DELETE,
        format!(
            "/v1/orgs/{}/datasets/{}/entity-links/{link_id}",
            dataset.0, dataset.1
        ),
        &headers,
    );
    let response =
        crate::delete_entity_link_with_audit(principal, state, dataset, link_id, audit.as_ref())
            .await;
    link_response(response, audit.as_ref()).await
}

async fn link_response(
    response: Response,
    audit: Option<&ImpersonatedMutation>,
) -> Result<Response, Refusal> {
    let response = operation_response(response).await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::MergePlan;
    use std::collections::BTreeMap;

    #[test]
    fn pre_merge_csv_keeps_the_browser_columns_and_renders_golden_values() {
        let plan = MergePlan {
            entity_id: "entity-1".into(),
            master_key: None,
            member_count: None,
            given_name: Some("Taylor".into()),
            family_name: Some("Jones, Jr.".into()),
            email: Some("taylor@example.test".into()),
            phone_e164: Some("+15555550100".into()),
            company_name: Some("Example Corporation".into()),
            domain: Some("example.test".into()),
            member_records: vec!["crm:12".into(), "web:14".into()],
            group_confidence: Some(98),
            master_record_key: Some("crm:12".into()),
            member_confidences: BTreeMap::new(),
        };
        let expected = concat!(
            "entity_id,master_key,member_count,member_records,golden_given_name,",
            "golden_family_name,golden_email,golden_phone_e164\n",
            "entity-1,crm:12,2,crm:12;web:14,Taylor,\"Jones, Jr.\",taylor@example.test,+15555550100\n",
        );
        assert_eq!(
            pre_merge_csv(std::slice::from_ref(&plan), EntityType::Person),
            expected
        );
        let account = concat!(
            "entity_id,master_key,member_count,member_records,golden_company_name,golden_domain,golden_phone_e164\n",
            "entity-1,crm:12,2,crm:12;web:14,Example Corporation,example.test,+15555550100\n",
        );
        assert_eq!(pre_merge_csv(&[plan], EntityType::Account), account);
    }
}
