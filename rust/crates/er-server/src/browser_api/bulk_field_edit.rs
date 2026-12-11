//! Plan and confirm a whole-search edit for the Rust Results page.

use axum::extract::{Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::{
    Json, Router,
    routing::{get, post},
};
use er_config::EntityType;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Workspace, dataset_access, not_found, require_same_origin};
use crate::dataset_for_lake;
use crate::web_mutation_audit::ImpersonatedMutation;
use crate::web_session::Refusal;
use crate::{
    AppState, MassUpdateItem, Principal, Role, connect_pg, dataset_or_404, dataset_overridable,
    duckfleet_reads, field_update_action, lake_reads, org_or_404, pg, read,
    refuse_unless_active_dataset, with_dataset_lake,
};

mod golden_selection;
use golden_selection::{MassEditSelection, match_golden_selection};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/results/field-edit/fields",
            get(fields),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/results/field-edit/preview",
            post(preview),
        )
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/results/field-edit/confirm",
            post(confirm),
        )
}

#[derive(Deserialize, Serialize, Clone)]
struct Edit {
    search: Option<String>,
    attribute: String,
    #[serde(flatten)]
    change: Change,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum Change {
    Set { value: String },
    Clear,
}

#[derive(Deserialize)]
struct Confirmation {
    #[serde(flatten)]
    edit: Edit,
    version: String,
}

#[derive(Serialize)]
struct Preview {
    count: usize,
    capped: bool,
    version: String,
}

#[derive(Serialize, Deserialize)]
struct SelectionSummary {
    count: usize,
    capped: bool,
}

#[derive(Serialize)]
struct Receipt {
    #[serde(flatten)]
    selection: SelectionSummary,
    apply_job: String,
}

async fn authorize(
    state: &AppState,
    web: &Workspace,
    dataset: &(String, String),
    headers: &HeaderMap,
) -> Result<(crate::web_session::BrowserIdentity, Principal), Refusal> {
    require_same_origin(web, headers)?;
    let (identity, principal) = dataset_access(state, dataset, headers).await?;
    crate::guard(&principal, &dataset.0, Role::Steward).map_err(|_| {
        Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "a steward role is required".into(),
        )
    })?;
    Ok((identity, principal))
}

fn input_err(_: JsonRejection) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        "send a valid field edit".into(),
    )
}

fn dataset_error(status: StatusCode) -> Refusal {
    match status {
        StatusCode::NOT_FOUND => not_found(),
        StatusCode::CONFLICT => Refusal(
            StatusCode::CONFLICT,
            "dataset_not_active",
            "the dataset is not active".into(),
        ),
        StatusCode::SERVICE_UNAVAILABLE => lake_error(),
        _ => Refusal(
            StatusCode::BAD_GATEWAY,
            "internal",
            "could not prepare the field edit".into(),
        ),
    }
}

fn lake_error() -> Refusal {
    Refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "lake_unavailable",
        "could not read the Results search".into(),
    )
}

fn invalid(message: &str) -> Refusal {
    Refusal(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation",
        message.into(),
    )
}

fn check_field(edit: &Edit, dataset: &pg::DatasetDetail) -> Result<(), Refusal> {
    if dataset_overridable(&dataset.entity_type).contains(&edit.attribute.as_str()) {
        Ok(())
    } else {
        Err(invalid("choose an editable golden field for this dataset"))
    }
}

#[derive(Serialize)]
struct FieldOptions {
    fields: &'static [&'static str],
}

async fn fields(
    State(state): State<AppState>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<FieldOptions>, Refusal> {
    let (_, principal) = dataset_access(&state, &dataset, &headers).await?;
    crate::guard(&principal, &dataset.0, Role::Steward).map_err(|_| {
        Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "a steward role is required".into(),
        )
    })?;
    let row = dataset_for_lake(&state, &dataset.0, &dataset.1)
        .await
        .map_err(|response| dataset_error(response.status()))?;
    Ok(Json(FieldOptions {
        fields: dataset_overridable(&row.entity_type),
    }))
}

async fn preview(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<Edit>, JsonRejection>,
) -> Result<Json<Preview>, Refusal> {
    authorize(&state, &web, &dataset, &headers).await?;
    let Json(edit) = input.map_err(input_err)?;
    let dsn = state.dsn.as_deref().ok_or_else(lake_error)?;
    let client = connect_pg(dsn)
        .await
        .map_err(|response| dataset_error(response.status()))?;
    let org = org_or_404(&client, &dataset.0)
        .await
        .map_err(|response| dataset_error(response.status()))?;
    let row = dataset_or_404(&client, &org, &dataset.1)
        .await
        .map_err(|response| dataset_error(response.status()))?;
    refuse_unless_active_dataset(&org, &row, "field edits")
        .map_err(|response| dataset_error(response.status()))?;
    check_field(&edit, &row)?;
    let dataset_id = row.id.clone();
    let (snapshot, selected) = search(&state, row, edit.search.clone()).await?;
    if selected.entity_ids.is_empty() {
        return Err(invalid("no records match the current search"));
    }
    Ok(Json(Preview {
        count: selected.entity_ids.len(),
        capped: selected.capped,
        version: version(&dataset_id, snapshot, &edit, &selected),
    }))
}

async fn confirm(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(dataset): Path<(String, String)>,
    headers: HeaderMap,
    input: Result<Json<Confirmation>, JsonRejection>,
) -> Result<Json<Receipt>, Refusal> {
    let (identity, principal) = authorize(&state, &web, &dataset, &headers).await?;
    let Json(input) = input.map_err(input_err)?;
    if input.version.len() != 64 || !input.version.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("a field-edit preview is required"));
    }
    let dsn = state.dsn.as_deref().ok_or_else(lake_error)?;
    let mut client = connect_pg(dsn)
        .await
        .map_err(|response| dataset_error(response.status()))?;
    let (org, ds) = dataset;
    let tenant = org_or_404(&client, &org)
        .await
        .map_err(|response| dataset_error(response.status()))?;
    let row = dataset_or_404(&client, &tenant, &ds)
        .await
        .map_err(|response| dataset_error(response.status()))?;
    let tx = client.transaction().await?;
    let locked = er_entities::dataset::read::lock_for_source_draft(&tx, &row.id)
        .await?
        .into_iter()
        .find(|entry| entry.org_id == tenant.id && entry.state != "purging")
        .ok_or_else(not_found)?;
    let key = format!(
        "browser-field-edit:{}",
        pg::hash_secret(&json!([row.id, input.edit, input.version]).to_string())
    );
    if let Some(job) = er_entities::job::read::by_idempotency_key(&tx, &tenant.id, &key)
        .await?
        .into_iter()
        .next()
    {
        let selection = serde_json::from_value(job.params["field_edit"].clone()).map_err(|_| {
            Refusal(
                StatusCode::BAD_GATEWAY,
                "internal",
                "the saved field-edit receipt is unavailable".into(),
            )
        })?;
        return Ok(Json(Receipt {
            selection,
            apply_job: job.id,
        }));
    }
    refuse_unless_active_dataset(&tenant, &row, "field edits")
        .map_err(|response| dataset_error(response.status()))?;
    if locked.state != "active" {
        return Err(Refusal(
            StatusCode::CONFLICT,
            "dataset_not_active",
            "the dataset is not active".into(),
        ));
    }
    let dataset_id = row.id.clone();
    let edit = input.edit;
    check_field(&edit, &row)?;
    let (snapshot, selected) = search(&state, row, edit.search.clone()).await?;
    if selected.entity_ids.is_empty()
        || version(&dataset_id, snapshot, &edit, &selected) != input.version
    {
        return Err(Refusal(
            StatusCode::CONFLICT,
            "conflict",
            "the Results changed while you reviewed the edit".into(),
        ));
    }
    let audit = ImpersonatedMutation::for_workspace(
        &identity.actor,
        &org,
        Method::POST,
        format!("/app-api/orgs/{org}/datasets/{ds}/results/field-edit/confirm"),
        &headers,
    );
    let receipt = stage_edit(
        &tx,
        &principal,
        (&tenant.id, &org, &dataset_id),
        &edit,
        selected,
        &key,
    )
    .await?;
    if let Some(audit) = &audit {
        audit.record(&tx).await?;
    }
    tx.commit().await?;
    if audit.is_some() {
        ImpersonatedMutation::log_success();
    }
    Ok(Json(receipt))
}

fn version(dataset_id: &str, snapshot: i64, edit: &Edit, selected: &MassEditSelection) -> String {
    pg::hash_secret(
        &json!([
            dataset_id,
            snapshot,
            edit,
            selected.entity_ids,
            selected.capped
        ])
        .to_string(),
    )
}

async fn search(
    state: &AppState,
    row: pg::DatasetDetail,
    query: Option<String>,
) -> Result<(i64, MassEditSelection), Refusal> {
    let entity_type = if row.entity_type == "account" {
        EntityType::Account
    } else {
        EntityType::Person
    };
    if let Some(config) = state.duckfleet_reads.clone() {
        let config = config.map_err(|_| lake_error())?;
        return lake_reads::run(move || {
            let mut session = config
                .open(&row.org_id, &row.id)
                .map_err(|_| lake_error())?;
            let result = duckfleet_reads::page_start(&session, None)
                .map_err(|_| lake_error())
                .and_then(|(snapshot, _)| {
                    match_golden_selection(&session, entity_type, snapshot, query.as_deref())
                        .map(|selected| (snapshot, selected))
                        .map_err(|_| lake_error())
                });
            session.close().map_err(|_| lake_error())?;
            result
        })
        .await
        .map_err(|_| lake_error())?;
    }
    with_dataset_lake(row, move |session, _| {
        let snapshot = read::latest_snapshot(session).map_err(|_| lake_error())?;
        let selected = match_golden_selection(
            session.connection(),
            entity_type,
            snapshot,
            query.as_deref(),
        )
        .map_err(|_| lake_error())?;
        Ok((snapshot, selected))
    })
    .await
    .map_err(|response| dataset_error(response.status()))?
}

async fn stage_edit(
    tx: &tokio_postgres::Transaction<'_>,
    principal: &Principal,
    (org_id, org, dataset_id): (&str, &str, &str),
    edit: &Edit,
    selected: MassEditSelection,
    key: &str,
) -> Result<Receipt, tokio_postgres::Error> {
    let count = selected.entity_ids.len();
    let capped = selected.capped;
    let (value, clear) = match &edit.change {
        Change::Set { value } => (Some(value), false),
        Change::Clear => (None, true),
    };
    let actions = serde_json::Value::Array(
        selected
            .entity_ids
            .into_iter()
            .map(|entity_id| {
                let item = MassUpdateItem {
                    entity_id,
                    attribute: edit.attribute.clone(),
                    value: value.cloned(),
                    clear,
                };
                json!({"id":er_ids::new_v7(), "action":field_update_action(&item)})
            })
            .collect(),
    );
    er_entities::staged_steward_action::create::stage_batch(
        tx,
        org_id,
        dataset_id,
        &actions,
        &principal.actor,
    )
    .await?;
    pg::audit(
        tx,
        &principal.actor,
        Some(org),
        None,
        "steward.mass_update",
        &json!({ "count": count }),
    )
    .await?;
    // The job provides its own ID on both initial acceptance and replay.
    let selection = SelectionSummary { count, capped };
    let params = json!({"skip_ingest":true,"field_edit":selection});
    let job = pg::enqueue(
        tx,
        org_id,
        Some(dataset_id),
        "apply_corrections",
        0,
        Some(key),
        Some(&params),
        principal.provenance(),
    )
    .await?;
    Ok(Receipt {
        selection,
        apply_job: job.id,
    })
}
