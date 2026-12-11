//! The DDL emitter. Lake DDL is rendered by `er_schema::model::create_table_sql`
//! fed from the catalog — the same renderer the registry uses today, so the
//! generated statement is byte-for-byte what `er-schema` would have produced.

use er_entity_spec::Entity;

use crate::convert::{ConvertError, to_lake_table_spec};

/// The `CREATE TABLE` statement for an entity's lake relation.
pub fn emit_lake_ddl(entity: &Entity) -> Result<String, ConvertError> {
    let spec = to_lake_table_spec(entity)?;
    Ok(er_schema::model::create_table_sql(&spec)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lake_ddl_preserves_a_not_null_columns_default() {
        let mut entity: Entity = serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/golden_record/entity.yaml"
        )))
        .unwrap();
        entity.columns.push(er_entity_spec::Column {
            name: "ingestion_state".to_string(),
            col_type: er_entity_spec::ColumnType::Varchar,
            nullable: false,
            description: "A migration probe.".to_string(),
            visibility: er_entity_spec::Visibility::Public,
            volatile: false,
            default: Some("'pending'".to_string()),
            serial: false,
            references: None,
            accepted_values: None,
        });

        let ddl = emit_lake_ddl(&entity).unwrap();
        assert!(
            ddl.contains("ingestion_state VARCHAR NOT NULL DEFAULT 'pending'"),
            "{ddl}"
        );
    }
}
