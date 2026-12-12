//! Reading the live Postgres schema into [`LiveColumn`] values via
//! `information_schema.columns`, normalising the reported types to the entity
//! vocabulary's spelling so the comparison is apples to apples.

use std::collections::BTreeMap;

use tokio_postgres::Client;

use crate::{LiveColumn, LivePostgres, normalize_default};

/// Read the `public.*` columns of the given relations, in ordinal order, keyed by
/// bare relation name.
///
/// # Errors
/// Propagates the query error.
pub async fn read_postgres_columns(
    client: &Client,
    relations: &[String],
) -> Result<BTreeMap<String, Vec<LiveColumn>>, tokio_postgres::Error> {
    let rows = client
        .query(
            "SELECT table_name, column_name, data_type, is_nullable, column_default \
             FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = ANY($1) \
             ORDER BY table_name, ordinal_position",
            &[&relations],
        )
        .await?;

    let mut out: BTreeMap<String, Vec<LiveColumn>> = BTreeMap::new();
    for row in rows {
        let table: String = row.get("table_name");
        let name: String = row.get("column_name");
        let data_type: String = row.get("data_type");
        let nullable = row.get::<_, String>("is_nullable") == "YES";
        let default = row
            .get::<_, Option<String>>("column_default")
            .map(|expression| normalize_default(&expression));
        out.entry(table).or_default().push(LiveColumn {
            name,
            type_name: normalize_pg_type(&data_type),
            nullable,
            default,
        });
    }
    Ok(out)
}

/// Read columns and enabled history triggers for the given relations.
///
/// # Errors
/// Propagates the query error.
pub async fn read_postgres_schema(
    client: &Client,
    relations: &[String],
) -> Result<LivePostgres, tokio_postgres::Error> {
    let columns = read_postgres_columns(client, relations).await?;
    let rows = client
        .query(
            "SELECT c.relname::text AS relation, t.tgname::text AS trigger_name, \
                    p.proname::text AS function_name \
             FROM pg_trigger t \
             JOIN pg_class c ON c.oid = t.tgrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_proc p ON p.oid = t.tgfoid \
             WHERE n.nspname = 'public' AND c.relname = ANY($1) \
               AND NOT t.tgisinternal AND t.tgenabled <> 'D'",
            &[&relations],
        )
        .await?;
    let mut history_triggers = std::collections::BTreeSet::new();
    for row in rows {
        let relation: String = row.get("relation");
        let trigger: String = row.get("trigger_name");
        let function: String = row.get("function_name");
        if trigger == format!("er_history_{relation}") && function == "er_history" {
            history_triggers.insert(format!("{relation}_history"));
        }
    }
    let index_rows = client
        .query(
            "SELECT c.relname::text AS name FROM pg_index i \
             JOIN pg_class c ON c.oid = i.indexrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' AND i.indisvalid",
            &[],
        )
        .await?;
    let valid_indexes = index_rows
        .into_iter()
        .map(|row| row.get::<_, String>("name"))
        .collect();
    let constraint_rows = client
        .query(
            "SELECT t.relname::text AS relation, a.attname::text AS column_name, \
                    c.contype::text AS kind \
             FROM pg_constraint c \
             JOIN pg_class t ON t.oid = c.conrelid \
             JOIN pg_namespace n ON n.oid = t.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1] \
             WHERE n.nspname = 'public' AND c.contype IN ('c', 'f') \
               AND cardinality(c.conkey) = 1",
            &[],
        )
        .await?;
    let constraints = constraint_rows
        .into_iter()
        .map(|row| {
            (
                row.get::<_, String>("relation"),
                row.get::<_, String>("column_name"),
                row.get::<_, String>("kind"),
            )
        })
        .collect();
    Ok(LivePostgres {
        columns,
        history_triggers,
        valid_indexes,
        constraints,
    })
}

/// Map an `information_schema.data_type` to the entity vocabulary's Postgres
/// spelling (what `ColumnType::postgres_type` returns).
fn normalize_pg_type(data_type: &str) -> String {
    match data_type {
        "timestamp with time zone" => "timestamptz",
        "timestamp without time zone" => "timestamp",
        "character varying" => "text",
        "ARRAY" => "text[]",
        other => other,
    }
    .to_string()
}
