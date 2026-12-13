//! Reading the live Postgres schema into [`LiveColumn`] values via
//! `information_schema.columns`, normalising the reported types to the entity
//! vocabulary's spelling so the comparison is apples to apples.

use std::collections::BTreeMap;

use tokio_postgres::Client;

use crate::{LiveColumn, LivePostgres, normalize_default};

/// One live Postgres index, including the properties automatic reconciliation
/// must check before replacing or dropping it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePostgresIndex {
    pub relation: String,
    pub definition: String,
    pub valid: bool,
    pub constraint_backed: bool,
}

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
            "SELECT table_c.relname::text AS relation, index_c.relname::text AS name, \
                    i.indisvalid, pg_get_indexdef(i.indexrelid) AS definition, \
                    EXISTS (SELECT 1 FROM pg_constraint con WHERE con.conindid = i.indexrelid) \
                        AS constraint_backed \
             FROM pg_index i \
             JOIN pg_class index_c ON index_c.oid = i.indexrelid \
             JOIN pg_class table_c ON table_c.oid = i.indrelid \
             JOIN pg_namespace n ON n.oid = index_c.relnamespace \
             WHERE n.nspname = 'public'",
            &[],
        )
        .await?;
    let indexes = index_rows
        .into_iter()
        .map(|row| {
            let name = row.get::<_, String>("name");
            let definition: String = row.get("definition");
            (
                name.clone(),
                LivePostgresIndex {
                    relation: row.get("relation"),
                    definition: normalize_postgres_index_definition(&definition),
                    valid: row.get("indisvalid"),
                    constraint_backed: row.get("constraint_backed"),
                },
            )
        })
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
        indexes,
        constraints,
    })
}

/// Canonicalize the spelling differences between generated `CREATE INDEX` and
/// `pg_get_indexdef`: `IF NOT EXISTS`, `USING btree`, literal text casts,
/// boolean-operand parentheses, and PostgreSQL's `IN` to `ANY (ARRAY[...])`
/// rewrite. Unknown or malformed shapes remain different rather than comparing
/// equal by accident.
#[must_use]
pub fn normalize_postgres_index_definition(sql: &str) -> String {
    let sql = sql.trim().trim_end_matches(';').trim();
    let (unique, rest) = if let Some(rest) = sql.strip_prefix("CREATE UNIQUE INDEX ") {
        ("UNIQUE ", rest)
    } else if let Some(rest) = sql.strip_prefix("CREATE INDEX ") {
        ("", rest)
    } else {
        return normalize_sql_spelling(sql);
    };
    let rest = rest.strip_prefix("IF NOT EXISTS ").unwrap_or(rest);
    let Some((name, tail)) = rest.split_once(" ON ") else {
        return normalize_sql_spelling(sql);
    };
    let tail = tail.strip_prefix("USING btree ").map_or(tail, |tail| tail);
    let tail = if let Some((relation, keys)) = tail.split_once(" USING btree ") {
        format!("{relation} {keys}")
    } else {
        tail.to_string()
    };
    let where_at = top_level_where(&tail);
    let (head, predicate) = where_at.map_or((tail.as_str(), None), |at| {
        (&tail[..at], Some(&tail[at + 7..]))
    });
    let Some(open) = head.find('(') else {
        return normalize_sql_spelling(sql);
    };
    let relation = head[..open].trim();
    let keys = normalize_sql_spelling(&head[open..]);
    let mut out = format!("CREATE {unique}INDEX {name} ON {relation} {keys}");
    if let Some(predicate) = predicate {
        out.push_str(" WHERE ");
        out.push_str(&normalize_index_predicate(predicate));
    }
    out
}

fn top_level_where(sql: &str) -> Option<usize> {
    let bytes = sql.as_bytes();
    let mut quote = None;
    let mut depth = 0_u32;
    let mut index = 0;
    while index + 7 <= bytes.len() {
        let byte = bytes[index];
        if let Some(delimiter) = quote {
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    index += 2;
                    continue;
                }
                quote = None;
            }
        } else {
            match byte {
                b'\'' | b'"' => quote = Some(byte),
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b' ' if depth == 0 && &sql[index..index + 7] == " WHERE " => return Some(index),
                _ => {}
            }
        }
        index += 1;
    }
    None
}

fn normalize_index_predicate(predicate: &str) -> String {
    let mut current = strip_literal_text_casts(predicate.trim());
    current = rewrite_any_arrays(&current);
    current = strip_boolean_operand_parentheses(&current);
    normalize_sql_spelling(&current)
}

fn strip_literal_text_casts(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut index = 0;
    let mut quote = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if !byte.is_ascii() {
            let ch = sql[index..].chars().next().expect("a UTF-8 boundary");
            out.push(ch);
            index += ch.len_utf8();
            continue;
        }
        out.push(byte as char);
        if let Some(delimiter) = quote {
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    out.push(delimiter as char);
                    index += 2;
                    continue;
                }
                quote = None;
                if delimiter == b'\'' {
                    let rest = &sql[index + 1..];
                    if rest.starts_with("::text") {
                        index += 1 + "::text".len();
                        continue;
                    }
                    if rest.starts_with("::character varying") {
                        index += 1 + "::character varying".len();
                        continue;
                    }
                }
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        }
        index += 1;
    }
    out
}

fn rewrite_any_arrays(sql: &str) -> String {
    let mut out = sql.to_string();
    while let Some(operator) = out.find(" = ANY (ARRAY[") {
        let Some(relative_end) = out[operator..].find("])") else {
            break;
        };
        let end = operator + relative_end + 2;
        let prefix = &out[..operator];
        let start = prefix
            .rfind(|ch: char| ch.is_whitespace() || ch == '(')
            .map_or(0, |at| at + 1);
        if start == operator {
            break;
        }
        let column = &out[start..operator];
        let list_start = operator + " = ANY (ARRAY[".len();
        let list = &out[list_start..end - 2];
        let replacement = format!("{column} IN ({list})");
        out.replace_range(start..end, &replacement);
    }
    out
}

fn strip_boolean_operand_parentheses(sql: &str) -> String {
    let mut current = sql.trim();
    while let Some(inner) = enclosing_parentheses(current) {
        current = inner.trim();
    }
    let bytes = current.as_bytes();
    let mut out = String::with_capacity(current.len());
    let mut index = 0;
    let mut quote = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if !byte.is_ascii() {
            let ch = current[index..].chars().next().expect("a UTF-8 boundary");
            out.push(ch);
            index += ch.len_utf8();
            continue;
        }
        if let Some(delimiter) = quote {
            out.push(byte as char);
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    out.push(delimiter as char);
                    index += 2;
                    continue;
                }
                quote = None;
            }
            index += 1;
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
            out.push(byte as char);
            index += 1;
            continue;
        }
        if byte != b'(' {
            out.push(byte as char);
            index += 1;
            continue;
        }
        let previous_output = out.trim_end();
        let boolean_operator = previous_output.ends_with(" AND")
            || previous_output.ends_with(" OR")
            || previous_output == "AND"
            || previous_output == "OR";
        let previous = previous_output.chars().last();
        let function_or_list = !boolean_operator
            && previous.is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == ']');
        let close = matching_parenthesis(current, index).unwrap_or(index);
        let inner = &current[index + 1..close];
        if function_or_list || has_top_level_boolean(inner) {
            out.push('(');
        } else {
            let normalized = strip_boolean_operand_parentheses(inner);
            out.push_str(&normalized);
            index = close + 1;
            continue;
        }
        index += 1;
    }
    out
}

fn enclosing_parentheses(expression: &str) -> Option<&str> {
    if !expression.starts_with('(') {
        return None;
    }
    let close = matching_parenthesis(expression, 0)?;
    (close == expression.len() - 1).then(|| &expression[1..close])
}

fn matching_parenthesis(expression: &str, open: usize) -> Option<usize> {
    let bytes = expression.as_bytes();
    let mut quote = None;
    let mut depth = 0_u32;
    let mut index = open;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(delimiter) = quote {
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    index += 2;
                    continue;
                }
                quote = None;
            }
        } else {
            match byte {
                b'\'' | b'"' => quote = Some(byte),
                b'(' => depth += 1,
                b')' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                _ => {}
            }
        }
        index += 1;
    }
    None
}

fn has_top_level_boolean(expression: &str) -> bool {
    let bytes = expression.as_bytes();
    let mut quote = None;
    let mut depth = 0_u32;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(delimiter) = quote {
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    index += 2;
                    continue;
                }
                quote = None;
            }
        } else {
            match byte {
                b'\'' | b'"' => quote = Some(byte),
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b'A' | b'O'
                    if depth == 0
                        && (expression[index..].starts_with("AND ")
                            || expression[index..].starts_with("OR ")) =>
                {
                    return true;
                }
                _ => {}
            }
        }
        index += 1;
    }
    false
}

fn normalize_sql_spelling(sql: &str) -> String {
    let mut spaced = String::with_capacity(sql.len());
    let mut quote = None;
    let mut whitespace = false;
    for ch in sql.trim().chars() {
        if let Some(delimiter) = quote {
            spaced.push(ch);
            if ch == delimiter {
                quote = None;
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            if whitespace && !spaced.is_empty() && !spaced.ends_with(',') && !spaced.ends_with('(')
            {
                spaced.push(' ');
            }
            whitespace = false;
            quote = Some(ch);
            spaced.push(ch);
        } else if ch.is_whitespace() {
            whitespace = true;
        } else {
            if whitespace
                && !spaced.is_empty()
                && ch != ','
                && ch != ')'
                && ch != '('
                && !spaced.ends_with('(')
                && !spaced.ends_with(',')
            {
                spaced.push(' ');
            }
            whitespace = false;
            if ch == ',' {
                while spaced.ends_with(' ') {
                    spaced.pop();
                }
            }
            spaced.push(ch);
        }
    }
    spaced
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

#[cfg(test)]
mod tests {
    use super::normalize_postgres_index_definition as normalize;

    #[test]
    fn postgres_index_spelling_normalizes_without_erasing_real_changes() {
        let pairs = [
            (
                "CREATE INDEX IF NOT EXISTS probe_plain ON public.probe (id);",
                "CREATE INDEX probe_plain ON public.probe USING btree (id)",
            ),
            (
                "CREATE UNIQUE INDEX IF NOT EXISTS probe_partial ON public.probe (state, updated_at) WHERE state = 'active';",
                "CREATE UNIQUE INDEX probe_partial ON public.probe USING btree (state, updated_at) WHERE (state = 'active'::text)",
            ),
            (
                "CREATE INDEX IF NOT EXISTS probe_expr ON public.probe (lower(id)) WHERE updated_at IS NOT NULL;",
                "CREATE INDEX probe_expr ON public.probe USING btree (lower(id)) WHERE (updated_at IS NOT NULL)",
            ),
            (
                "CREATE INDEX IF NOT EXISTS probe_compound ON public.probe (id) WHERE state = 'active' AND updated_at IS NOT NULL;",
                "CREATE INDEX probe_compound ON public.probe USING btree (id) WHERE ((state = 'active'::text) AND (updated_at IS NOT NULL))",
            ),
            (
                "CREATE INDEX IF NOT EXISTS probe_in ON public.probe (id) WHERE state IN ('queued','running') AND updated_at IS NULL;",
                "CREATE INDEX probe_in ON public.probe USING btree (id) WHERE ((state = ANY (ARRAY['queued'::text, 'running'::text])) AND (updated_at IS NULL))",
            ),
        ];
        for (declared, live) in pairs {
            assert_eq!(normalize(declared), normalize(live), "{declared}\n{live}");
        }

        let declared = "CREATE INDEX probe_plain ON public.probe (id)";
        for changed in [
            "CREATE UNIQUE INDEX probe_plain ON public.probe USING btree (id)",
            "CREATE INDEX probe_plain ON public.probe USING hash (id)",
            "CREATE INDEX probe_plain ON public.probe USING btree (state)",
            "CREATE INDEX probe_plain ON public.probe USING btree (id) WHERE state = 'active'",
        ] {
            assert_ne!(normalize(declared), normalize(changed), "{changed}");
        }
    }

    #[test]
    fn postgres_index_normalization_preserves_utf8_predicates() {
        let normalized = normalize(
            "CREATE INDEX probe_unicode ON public.probe (id) WHERE state = 'actifé'::text",
        );
        assert!(normalized.contains("'actifé'"), "{normalized}");
    }
}
