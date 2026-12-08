//! Edit one source in the active configuration while retaining the customer's YAML.

use std::str::FromStr;

use axum::http::StatusCode;
use axum::response::Response;
use er_config::{SourceSpec, config_hash, load_config_str};
use thiserror::Error;
use yaml_edit::{Document, YamlFile};

use super::{AppState, Principal, SourceDraftIn, pg};

pub(super) enum Rejection {
    Invalid(String),
    Conflict(String),
    Db(tokio_postgres::Error),
    RegistryUnavailable,
    MissingDataset,
    Scope(Box<Response>),
}

impl axum::response::IntoResponse for Rejection {
    fn into_response(self) -> Response {
        match self {
            Self::Invalid(message) => super::detail_err(StatusCode::UNPROCESSABLE_ENTITY, message),
            Self::Conflict(message) => super::detail_err(StatusCode::CONFLICT, message),
            Self::Db(error) => super::pg_err(error),
            Self::RegistryUnavailable => super::config_registry_unavailable(),
            Self::MissingDataset => super::detail_err(StatusCode::NOT_FOUND, "dataset not found"),
            Self::Scope(response) => *response,
        }
    }
}

impl From<Box<Response>> for Rejection {
    fn from(response: Box<Response>) -> Self {
        Self::Scope(response)
    }
}

impl From<tokio_postgres::Error> for Rejection {
    fn from(error: tokio_postgres::Error) -> Self {
        Self::Db(error)
    }
}

impl SourceDraftIn {
    fn spec(&self, entity_type: &str) -> Result<SourceSpec, Rejection> {
        if !super::valid_source_segment(&self.name) {
            return Err(Rejection::Invalid(
                "source name must contain only letters, numbers, underscores or hyphens".into(),
            ));
        }
        if self.priority_rank < 1
            || self.record_id_column.trim().is_empty()
            || self.updated_at_column.trim().is_empty()
            || self.date_format.trim().is_empty()
        {
            return Err(Rejection::Invalid("provide a positive priority rank, record ID column, change-time column and date format".into()));
        }
        let entity_type = super::provision::parse_entity_type(entity_type).ok_or_else(|| {
            Rejection::Conflict("This dataset type does not support CSV mapping.".into())
        })?;
        let attributes = er_config::canonical_attributes(entity_type);
        if self.mappings.iter().any(|mapping| {
            !attributes.contains(&mapping.attribute.as_str()) || mapping.column.trim().is_empty()
        }) {
            return Err(Rejection::Invalid(
                "each mapping needs a canonical attribute and source column".into(),
            ));
        }
        let spec = SourceSpec {
            adapter: "csv".into(),
            priority_rank: self.priority_rank,
            record_id_column: self.record_id_column.clone(),
            updated_at_column: self.updated_at_column.clone(),
            date_format: self.date_format.clone(),
            columns: self
                .mappings
                .iter()
                .map(|entry| (entry.attribute.clone(), entry.column.clone()))
                .collect(),
        };
        if spec.columns.len() != self.mappings.len() {
            return Err(Rejection::Invalid(
                "a canonical attribute may appear only once".into(),
            ));
        }
        if spec.columns.len() != attributes.len() {
            return Err(Rejection::Invalid(
                "map each canonical attribute before saving a source draft".into(),
            ));
        }
        Ok(spec)
    }
}

pub(super) async fn persist(
    principal: &Principal,
    state: &AppState,
    org: &str,
    ds: &str,
    body: &SourceDraftIn,
) -> Result<(StatusCode, i64, String), Rejection> {
    let dsn = state.dsn.as_deref().ok_or(Rejection::RegistryUnavailable)?;
    let mut client = super::connect_pg(dsn).await?;
    let org_row = super::org_or_404(&client, org).await?;
    let dataset = super::dataset_or_404(&client, &org_row, ds).await?;
    pg::set_actor(&client, &principal.actor).await?;
    let tx = client.transaction().await?;
    let result = persist_in_transaction(&tx, principal, &org_row.id, &dataset.id, body).await?;
    tx.commit().await?;
    Ok(result)
}

pub(super) async fn persist_in_transaction(
    tx: &tokio_postgres::Transaction<'_>,
    principal: &Principal,
    org_id: &str,
    dataset_id: &str,
    body: &SourceDraftIn,
) -> Result<(StatusCode, i64, String), Rejection> {
    // Config hashes sort keys. The ordered edit is the identity of this command:
    // a retry from the same actor and base version recovers its accepted draft.
    let fingerprint = pg::hash_secret(
        &serde_json::to_string(&(&principal.actor, body)).expect("source fields serialize"),
    );
    let locked = er_entities::dataset::read::lock_for_source_draft(tx, dataset_id)
        .await?
        .into_iter()
        .find(|r| r.org_id == org_id && r.state != "purging")
        .ok_or(Rejection::MissingDataset)?;
    if let Some(first) =
        er_entities::config_version::read::by_source_draft_fingerprint(tx, dataset_id, &fingerprint)
            .await?
            .into_iter()
            .next()
    {
        return Ok((StatusCode::OK, first.version, first.config_hash));
    }
    if locked.active_config_version != Some(body.base_version) {
        return Err(Rejection::Conflict(
            "The active configuration changed. Reload it before saving this source.".into(),
        ));
    }
    let source = body.spec(&locked.entity_type)?;
    let active = er_entities::config_version::read::by_version(tx, dataset_id, body.base_version)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| Rejection::Conflict("active config version is unavailable".into()))?;
    let (edited, hash) = append(&active.yaml, &body.name, &source).map_err(|error| {
        let message = super::errfmt::chain(&error);
        match error {
            EditError::NameTaken(_) | EditError::RankTaken(_) => Rejection::Conflict(message),
            _ => Rejection::Invalid(message),
        }
    })?;
    let version = pg::insert_config_version(
        tx,
        org_id,
        Some(dataset_id),
        &edited,
        &hash,
        &principal.actor,
        Some(&fingerprint),
    )
    .await?;
    Ok((StatusCode::CREATED, version, hash))
}

#[derive(Debug, Error)]
pub(super) enum EditError {
    #[error("a source named {0} already exists")]
    NameTaken(String),
    #[error("source priority rank {0} is already in use")]
    RankTaken(i64),
    #[error("the configuration is missing a sources mapping")]
    MissingSources,
    #[error("reading the configuration")]
    Config(#[from] er_config::ConfigError),
    #[error("editing the YAML document")]
    Edit(#[from] yaml_edit::YamlError),
    #[error("encoding the source mapping")]
    Encode(#[from] serde_norway::Error),
}

/// Append a new source to an editable copy. Its hash uses the engine's canonical form.
pub(super) fn append(
    yaml: &str,
    name: &str,
    source: &SourceSpec,
) -> Result<(String, String), EditError> {
    let config = load_config_str(yaml)?;
    if config.sources.contains_key(name) {
        return Err(EditError::NameTaken(name.into()));
    }
    if config
        .sources
        .values()
        .any(|other| other.priority_rank == source.priority_rank)
    {
        return Err(EditError::RankTaken(source.priority_rank));
    }
    // A typed reserialization of the whole config would discard customer comments.
    // Only the new entry is serialized. Using YamlFile also retains document markers.
    let file = YamlFile::from_str(yaml)?;
    let sources = file
        .document()
        .and_then(|doc| doc.get_mapping("sources"))
        .ok_or(EditError::MissingSources)?;
    let entry = Document::from_str(&serde_norway::to_string(source)?)?;
    sources.set(name, entry.as_mapping().ok_or(EditError::MissingSources)?);
    let edited = file.to_string();
    let hash = config_hash(&load_config_str(&edited)?);
    Ok((edited, hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = include_str!("../../../../fixtures/static/acct_10/config.yaml");

    #[test]
    fn appending_preserves_existing_config_comments_and_column_order() {
        let base = load_config_str(BASE).unwrap();
        let mut source = base.sources["crm"].clone();
        source.priority_rank = base
            .sources
            .values()
            .map(|s| s.priority_rank)
            .max()
            .unwrap()
            + 1;
        source.columns = [
            ("company_name".to_owned(), "Company: Name".to_owned()),
            ("domain".to_owned(), "URL #1".to_owned()),
            ("addr_city".to_owned(), "City".to_owned()),
        ]
        .into_iter()
        .collect();
        let (edited, hash) = append(BASE, "incoming", &source).unwrap();
        let mut config = load_config_str(&edited).unwrap();
        assert_eq!(hash, config_hash(&config));
        let added = config.sources.remove("incoming").unwrap();
        assert_eq!(
            added.columns.iter().collect::<Vec<_>>(),
            source.columns.iter().collect::<Vec<_>>()
        );
        for (name, old) in &base.sources {
            assert!(config.sources[name].columns.iter().eq(old.columns.iter()));
        }
        assert_eq!(config, base);
        for line in BASE
            .lines()
            .filter(|line| line.trim_start().starts_with('#'))
        {
            assert!(edited.contains(line));
        }
        assert!(matches!(
            append(&edited, "incoming", &source),
            Err(EditError::NameTaken(_))
        ));
        assert!(matches!(
            append(&edited, "another", &source),
            Err(EditError::RankTaken(_))
        ));
    }
}
