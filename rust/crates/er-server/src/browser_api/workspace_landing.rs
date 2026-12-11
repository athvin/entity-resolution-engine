//! Resolve the browser workspace's landing page from the current tenant state.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::{cookie_value, login, not_found, session_hash};
use crate::web_session::Refusal;
use crate::{AppState, connect_pg, org_or_404, valid_org_name, web_session, web_signup};

pub(super) async fn enter(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    if !valid_org_name(&org) {
        return Err(not_found());
    }
    let original = format!("/{org}");
    let Ok(hash) = session_hash(&headers) else {
        return Ok(login(&original));
    };
    let actor = match web_session::read_identity(&state, &hash).await {
        Ok(actor) => actor,
        Err(error) if error.0 == StatusCode::UNAUTHORIZED => return Ok(login(&original)),
        Err(error) => return Err(error),
    };
    if let Some(acting_org) = actor.acting_org()
        && acting_org != org
        && valid_org_name(acting_org)
    {
        return Ok(Redirect::temporary(&format!("/{acting_org}")).into_response());
    }
    actor.tenant_principal(&org, &headers)?;
    if web_signup::resume_on_workspace_entry(&state, &actor.actor.user_id, &org).await? {
        return Ok(Redirect::temporary(&format!("/welcome?org={org}")).into_response());
    }
    let manage = format!("/{org}/datasets");
    let Ok(names) = live_datasets(&state, &org).await else {
        return Ok(Redirect::temporary(&manage).into_response());
    };
    let saved = remembered_dataset(&headers, &org);
    let next = dataset_destination(&org, &names, saved.as_deref());
    Ok(Redirect::temporary(&next).into_response())
}

async fn live_datasets(state: &AppState, org: &str) -> Result<Vec<String>, Refusal> {
    let dsn = state.dsn.as_deref().ok_or_else(not_found)?;
    let client = connect_pg(dsn).await.map_err(|_| not_found())?;
    let tenant = org_or_404(&client, org).await.map_err(|_| not_found())?;
    Ok(
        er_entities::dataset::read::list_for_org(&client, &tenant.id)
            .await?
            .into_iter()
            .filter(|dataset| dataset.state != "purging")
            .map(|dataset| dataset.name)
            .collect(),
    )
}

#[derive(Deserialize)]
struct Preference {
    dataset: String,
}

fn remembered_dataset(headers: &HeaderMap, org: &str) -> Option<String> {
    let choice = cookie_value(headers, "er_privacy_v1")?;
    if !matches!(
        choice.strip_suffix("+pages").unwrap_or(choice),
        "dataset" | "both"
    ) {
        return None;
    }
    let encoded = cookie_value(headers, &format!("er_last_ds_{org}"))?;
    if encoded.contains('&') {
        return None;
    }
    let preference =
        serde_urlencoded::from_str::<Preference>(&format!("dataset={encoded}")).ok()?;
    valid_org_name(&preference.dataset).then_some(preference.dataset)
}

fn dataset_destination(org: &str, names: &[String], saved: Option<&str>) -> String {
    if names.is_empty() {
        return format!("/{org}/datasets/new");
    }
    if let Some(name) = saved.filter(|saved| names.iter().any(|name| name == saved)) {
        return format!("/{org}/{name}/dashboard");
    }
    if let [only] = names {
        format!("/{org}/{only}/dashboard")
    } else {
        format!("/{org}/datasets")
    }
}
