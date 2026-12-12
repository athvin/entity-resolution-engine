//! The Postgres DDL emitter. Unlike the lake (which carries nothing but NOT
//! NULL), control-plane tables carry the constraints the dispatcher's correctness
//! depends on: primary keys, defaults, references, `accepted_values` as CHECK
//! constraints, and secondary indexes (including partial unique indexes). Rendered
//! as plain text so the migration files read as the SQL they are.

use er_entity_spec::{Entity, Index, Store};

use crate::convert::ConvertError;

fn emit_table_base(entity: &Entity) -> String {
    let mut lines: Vec<String> = Vec::new();
    for column in &entity.columns {
        let pg_type = if column.serial {
            "bigserial"
        } else {
            column.col_type.postgres_type()
        };
        let mut col = format!("  {} {}", column.name, pg_type);
        if !column.nullable {
            col.push_str(" NOT NULL");
        }
        if let Some(default) = &column.default {
            col.push_str(&format!(" DEFAULT {default}"));
        }
        if let Some(reference) = &column.references {
            col.push_str(&format!(
                " REFERENCES {}({})",
                reference.relation, reference.column
            ));
        }
        if let Some(values) = &column.accepted_values {
            let set = values
                .iter()
                .map(|v| format!("'{}'", v.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ");
            col.push_str(&format!(" CHECK ({} IN ({set}))", column.name));
        }
        lines.push(col);
    }
    lines.push(format!("  PRIMARY KEY ({})", entity.key.join(", ")));
    if !entity.natural_key.is_empty() {
        lines.push(format!("  UNIQUE ({})", entity.natural_key.join(", ")));
    }
    format!(
        "CREATE TABLE IF NOT EXISTS public.{} (\n{}\n);\n",
        entity.relation,
        lines.join(",\n")
    )
}

/// Render one declared secondary index.
#[must_use]
pub fn emit_index_ddl(entity: &Entity, index: &Index) -> String {
    let unique = if index.unique { "UNIQUE " } else { "" };
    let cols = index.columns.join(", ");
    let where_clause = index
        .r#where
        .as_ref()
        .map(|w| format!(" WHERE {w}"))
        .unwrap_or_default();
    format!(
        "CREATE {unique}INDEX IF NOT EXISTS {} ON public.{} ({cols}){where_clause};\n",
        index.name, entity.relation
    )
}

fn emit_secondary_indexes(entity: &Entity) -> String {
    entity
        .indexes
        .iter()
        .map(|index| emit_index_ddl(entity, index))
        .collect()
}

fn emit_constraint_parity(entity: &Entity) -> String {
    let mut out = String::new();
    for column in &entity.columns {
        let mut wanted: Vec<(char, String)> = Vec::new();
        if let Some(values) = &column.accepted_values {
            let set = values
                .iter()
                .map(|v| format!("'{}'", v.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ");
            wanted.push(('c', format!("CHECK ({} IN ({set}))", column.name)));
        }
        if let Some(reference) = &column.references {
            wanted.push((
                'f',
                format!(
                    "FOREIGN KEY ({}) REFERENCES {}({})",
                    column.name, reference.relation, reference.column
                ),
            ));
        }
        for (kind, clause) in wanted {
            out.push_str(&format!(
                "DO $er$\nBEGIN\n  IF NOT EXISTS (\n    SELECT 1 FROM pg_constraint c\n    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]\n    WHERE c.conrelid = 'public.{rel}'::regclass AND c.contype = '{kind}'\n      AND cardinality(c.conkey) = 1 AND a.attname = '{col}'\n  ) THEN\n    ALTER TABLE public.{rel} ADD {clause} NOT VALID;\n  END IF;\nEND\n$er$;\n",
                rel = entity.relation,
                col = column.name,
            ));
        }
    }
    out
}

/// Render the table and constraint portion of a control-plane entity's DDL.
pub fn emit_postgres_table_ddl(entity: &Entity) -> Result<String, ConvertError> {
    if !entity.has_store(Store::Postgres) {
        return Err(ConvertError::WrongStore {
            entity: entity.name.clone(),
            store: Store::Postgres,
        });
    }
    let mut out = emit_table_base(entity);
    out.push_str(&emit_constraint_parity(entity));
    if let Some(companion) = emit_history_companion_table_ddl(entity) {
        out.push_str(&companion);
    }
    if let Some(trigger) = emit_history_companion_trigger_ddl(entity) {
        out.push_str(&trigger);
    }
    Ok(out)
}

/// Render only the secondary indexes for a control-plane entity.
pub fn emit_postgres_indexes(entity: &Entity) -> Result<String, ConvertError> {
    if !entity.has_store(Store::Postgres) {
        return Err(ConvertError::WrongStore {
            entity: entity.name.clone(),
            store: Store::Postgres,
        });
    }
    let mut out = emit_secondary_indexes(entity);
    if let Some(indexes) = emit_history_companion_indexes(entity) {
        out.push_str(&indexes);
    }
    Ok(out)
}

/// Render the `CREATE TABLE public.<relation>` statement plus its indexes for a
/// control-plane entity. The result is newline-terminated and ends each statement
/// with `;`.
pub fn emit_postgres_ddl(entity: &Entity) -> Result<String, ConvertError> {
    if !entity.has_store(Store::Postgres) {
        return Err(ConvertError::WrongStore {
            entity: entity.name.clone(),
            store: Store::Postgres,
        });
    }

    let mut out = emit_table_base(entity);
    out.push_str(&emit_secondary_indexes(entity));
    out.push_str(&emit_constraint_parity(entity));
    if let Some(companion) = emit_history_companion_ddl(entity) {
        out.push_str(&companion);
    }
    Ok(out)
}

/// One generated history-companion column, shared with the live schema differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryColumn {
    pub name: &'static str,
    pub type_name: &'static str,
    pub nullable: bool,
    pub default: Option<&'static str>,
    pub serial: bool,
}

/// The required physical column shape of every generated history companion.
pub const HISTORY_COMPANION_COLUMNS: [HistoryColumn; 7] = [
    HistoryColumn {
        name: "history_id",
        type_name: "bigint",
        nullable: false,
        default: None,
        serial: true,
    },
    HistoryColumn {
        name: "row_id",
        type_name: "text",
        nullable: false,
        default: None,
        serial: false,
    },
    HistoryColumn {
        name: "op",
        type_name: "text",
        nullable: false,
        default: None,
        serial: false,
    },
    HistoryColumn {
        name: "changed_at",
        type_name: "timestamptz",
        nullable: false,
        default: Some("now()"),
        serial: false,
    },
    HistoryColumn {
        name: "actor",
        type_name: "text",
        nullable: false,
        default: None,
        serial: false,
    },
    HistoryColumn {
        name: "old_row",
        type_name: "jsonb",
        nullable: true,
        default: None,
        serial: false,
    },
    HistoryColumn {
        name: "new_row",
        type_name: "jsonb",
        nullable: true,
        default: None,
        serial: false,
    },
];

fn emit_history_companion_table_ddl(entity: &Entity) -> Option<String> {
    if !entity.generate.history {
        return None;
    }
    let relation = &entity.relation;
    Some(format!(
        "CREATE TABLE IF NOT EXISTS public.{relation}_history (\n  \
         history_id bigserial NOT NULL,\n  \
         row_id text NOT NULL,\n  \
         op text NOT NULL CHECK (op IN ('insert', 'update', 'delete')),\n  \
         changed_at timestamptz NOT NULL DEFAULT now(),\n  \
         actor text NOT NULL,\n  \
         old_row jsonb,\n  \
         new_row jsonb,\n  \
         PRIMARY KEY (history_id)\n);\n"
    ))
}

fn emit_history_companion_indexes(entity: &Entity) -> Option<String> {
    if !entity.generate.history {
        return None;
    }
    let relation = &entity.relation;
    Some(format!(
        "CREATE INDEX IF NOT EXISTS {relation}_history_row_id ON public.{relation}_history (row_id);\n\
         CREATE INDEX IF NOT EXISTS {relation}_history_changed_at ON public.{relation}_history (changed_at);\n"
    ))
}

fn emit_history_companion_trigger_ddl(entity: &Entity) -> Option<String> {
    if !entity.generate.history {
        return None;
    }
    let relation = &entity.relation;
    Some(format!(
        "CREATE OR REPLACE TRIGGER er_history_{relation}\n  \
         AFTER INSERT OR UPDATE OR DELETE ON public.{relation}\n  \
         FOR EACH ROW EXECUTE FUNCTION public.er_history('{relation}_history');\n"
    ))
}

/// The history companion + trigger for a `history: true` entity: a generated
/// jsonb row-image ledger, not an entity. The trigger routes through the one
/// `public.er_history()` function (the baseline prelude) with the companion
/// name as its argument. `None` for entities without the flag.
#[must_use]
pub fn emit_history_companion_ddl(entity: &Entity) -> Option<String> {
    let mut out = emit_history_companion_table_ddl(entity)?;
    out.push_str(&emit_history_companion_indexes(entity)?);
    out.push_str(&emit_history_companion_trigger_ddl(entity)?);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_column_definitions_cover_the_emitted_companion() {
        let entity: Entity = serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/webhook/entity.yaml"
        )))
        .unwrap();
        let ddl = emit_history_companion_ddl(&entity).unwrap();
        for column in HISTORY_COMPANION_COLUMNS {
            assert!(ddl.contains(column.name), "missing {}: {ddl}", column.name);
            if let Some(default) = column.default {
                assert!(ddl.contains(default), "missing {default}: {ddl}");
            }
        }
        assert_eq!(HISTORY_COMPANION_COLUMNS.len(), 7);
    }

    #[test]
    fn restored_constraints_remain_not_valid_for_the_contract_phase() {
        let entity: Entity = serde_norway::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../entities/tag/entity.yaml"
        )))
        .unwrap();
        let ddl = emit_postgres_ddl(&entity).unwrap();

        assert!(ddl.contains("ADD CHECK (kind IN ('user', 'system')) NOT VALID"));
        assert!(ddl.contains("ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID"));
        assert!(
            !ddl.contains("VALIDATE CONSTRAINT"),
            "baseline replay must leave validation to the contract phase"
        );
    }
}
