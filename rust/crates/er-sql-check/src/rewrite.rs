//! The rewrite step: what DataFusion's parser cannot read is removed before
//! planning. On the lake that is DuckLake's `AT (VERSION => $snapshot)`
//! time-travel clause (sqlparser 0.59 cannot parse the `=>`); on the control
//! store it also covers conflict-target predicates and PostgreSQL row locks.
//! Each removal records what it stripped so a later pass can enforce the rule it
//! stood for (E006, the pinned-snapshot rule).

use std::sync::LazyLock;

use regex::Regex;

fn mask_range(bytes: &mut [u8], start: usize, end: usize) {
    for byte in &mut bytes[start..end] {
        if *byte != b'\n' && *byte != b'\r' {
            *byte = b' ';
        }
    }
}

fn dollar_quote_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut end = start + 1;
    if bytes.get(end) == Some(&b'$') {
        return Some(end + 1);
    }
    if !bytes
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
    {
        return None;
    }
    end += 1;
    while bytes
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        end += 1;
    }
    (bytes.get(end) == Some(&b'$')).then_some(end + 1)
}

/// Replace literals, quoted identifiers, and comments with same-width spaces so
/// regex-based structural rewrites can match SQL code without touching SQL data.
pub(crate) fn sql_code_mask(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut masked = bytes.to_vec();
    let mut index = 0;
    while index < bytes.len() {
        let start = index;
        match bytes[index] {
            quote @ (b'\'' | b'"') => {
                let backslash_escapes = quote == b'\''
                    && start > 0
                    && matches!(bytes[start - 1], b'e' | b'E')
                    && (start == 1
                        || !bytes[start - 2].is_ascii_alphanumeric() && bytes[start - 2] != b'_');
                index += 1;
                while index < bytes.len() {
                    if backslash_escapes && bytes[index] == b'\\' && index + 1 < bytes.len() {
                        index += 2;
                    } else if bytes[index] == quote {
                        if bytes.get(index + 1) == Some(&quote) {
                            index += 2;
                        } else {
                            index += 1;
                            break;
                        }
                    } else {
                        index += 1;
                    }
                }
                mask_range(&mut masked, start, index);
            }
            b'-' if bytes.get(index + 1) == Some(&b'-') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                mask_range(&mut masked, start, index);
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                let mut depth = 1;
                while index < bytes.len() && depth > 0 {
                    if bytes[index..].starts_with(b"/*") {
                        depth += 1;
                        index += 2;
                    } else if bytes[index..].starts_with(b"*/") {
                        depth -= 1;
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
                mask_range(&mut masked, start, index);
            }
            b'$' => {
                if let Some(delimiter_end) = dollar_quote_end(bytes, index) {
                    let delimiter = &sql[index..delimiter_end];
                    index = sql[delimiter_end..]
                        .find(delimiter)
                        .map_or(bytes.len(), |relative| {
                            delimiter_end + relative + delimiter.len()
                        });
                    mask_range(&mut masked, start, index);
                } else {
                    index += 1;
                }
            }
            _ => index += 1,
        }
    }
    String::from_utf8(masked).expect("masking preserves UTF-8 boundaries")
}

/// `AT (VERSION => $snapshot)` or `AT (VERSION => 42)`, tolerant of whitespace.
static SNAPSHOT_PIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s+AT\s*\(\s*VERSION\s*=>\s*(\$?\w+)\s*\)").unwrap());

/// A DuckDB named function argument prefix, `name := `. DataFusion's planner
/// rejects named arguments (e.g. `struct_pack(key := a, value := b)`), so the
/// prefix is dropped — the arguments become positional, which is all the analyser
/// needs for schema inference. `:=` never appears elsewhere in the analysed SQL.
static NAMED_ARG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z_]\w*\s*:=\s*").unwrap());

/// Drop DuckDB named-argument prefixes (`name :=`), leaving positional arguments
/// the planner accepts. Used for the engine's stage SQL (`struct_pack(key := ..)`).
#[must_use]
pub fn strip_named_args(sql: &str) -> String {
    NAMED_ARG.replace_all(sql, "").into_owned()
}

/// A `::json` / `::jsonb` postfix cast. DataFusion's planner has no JSON SQL type;
/// the analyser treats JSON as text anyway, so the cast is rewritten to `::varchar`.
static JSON_CAST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)::jsonb?\b").unwrap());

/// Rewrite `::json` / `::jsonb` casts to `::varchar` so stage SQL that builds JSON
/// (`'{}'::json`, `to_json(..)::jsonb`) plans; JSON is text to the analyser.
#[must_use]
pub fn rewrite_json_casts(sql: &str) -> String {
    JSON_CAST.replace_all(sql, "::varchar").into_owned()
}

/// DuckDB map/struct subscript-field access `m[key].field`. DataFusion models no
/// map type and rejects dot access on the subscript result, so it is rewritten to
/// `element_at(m, key)` — the map + key column references stay resolved, while the
/// (literal) field name, which has nothing to validate, is dropped.
static MAP_SUBSCRIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\w+)\s*\[\s*(\w+)\s*\]\s*\.\s*\w+").unwrap());

/// Rewrite `m[key].field` subscript-field access to `element_at(m, key)`.
#[must_use]
pub fn rewrite_map_subscript(sql: &str) -> String {
    MAP_SUBSCRIPT
        .replace_all(sql, "element_at(${1}, ${2})")
        .into_owned()
}

/// The two lambda arguments `source_metadata` (er-std) emits, both
/// generator-fixed shapes. DataFusion
/// cannot plan a lambda, so each is dropped for planning (the enclosing
/// `list_filter`/`list_transform` stubs are variadic and type-preserving); the
/// runtime SQL is untouched.
///
/// These patterns are coupled to the exact text `er_std::sql::source_metadata`
/// emits: they moved from `k ->` to `lambda k:` when DuckDB 2.0 made the
/// single-arrow form a binder error. A mismatch here does not fail loudly — the
/// lambda simply survives into the planner and the statement stops planning, so
/// change both together.
static METADATA_FILTER_LAMBDA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r", lambda k: not list_contains\(\[[^\]]*\], k\)").unwrap());
static METADATA_TRANSFORM_LAMBDA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r", lambda k: struct_pack\(key := k, value := json_extract\(\w+, '/' \|\| replace\(replace\(k, '~', '~0'\), '/', '~1'\)\)\)",
    )
    .unwrap()
});

/// Drop the `source_metadata` lambda arguments (the generator-fixed shapes
/// above) so the metadata expression plans; everything else is untouched.
#[must_use]
pub fn rewrite_metadata_lambdas(sql: &str) -> String {
    let sql = METADATA_FILTER_LAMBDA.replace_all(sql, "");
    METADATA_TRANSFORM_LAMBDA.replace_all(&sql, "").into_owned()
}

/// The named dictionary generator's literal-only CASE lambda. As with metadata
/// lambdas, planning retains the list input/type; real DuckDB execution tests
/// prove replacement semantics. Any other lambda shape remains unplannable.
static DICTIONARY_LAMBDA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r", lambda word: case word(?: when '(?:[^']|'')*' then '(?:[^']|'')*')+ else word end",
    )
    .unwrap()
});

/// Remove only the fixed, literal-only named dictionary lambda for planning.
#[must_use]
pub fn rewrite_dictionary_lambdas(sql: &str) -> String {
    // Dictionary values are user literals. Lambda-shaped text inside a quoted
    // value is data and must survive the planning rewrite.
    let bytes = sql.as_bytes();
    let mut result = String::with_capacity(sql.len());
    let mut quote = None;
    let mut index = 0;
    let mut copied = 0;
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
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        } else if byte == b','
            && sql[index..].starts_with(", lambda word: case word")
            && let Some(found) = DICTIONARY_LAMBDA.find_at(sql, index)
            && found.start() == index
        {
            result.push_str(&sql[copied..index]);
            index = found.end();
            copied = index;
            continue;
        }
        index += 1;
    }
    result.push_str(&sql[copied..]);
    result
}

static CONFLICT_TARGET_WHERE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)(ON\s+CONFLICT\s*\([^)]*\))\s+WHERE\s+.*?\b(DO\s+(?:UPDATE|NOTHING))")
        .unwrap()
});
static UNSUPPORTED_LOCKING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s+FOR\s+(?:NO\s+KEY\s+UPDATE|KEY\s+SHARE|UPDATE|SHARE)(?:\s+OF\s+\w+(?:\s*,\s*\w+)*)?(?:\s+(?:NOWAIT|SKIP\s+LOCKED))?",
    )
    .unwrap()
});

/// Reduce PostgreSQL-only conflict-target predicates and locking strengths to
/// their parseable structural cores. The executed statement is never rewritten.
#[must_use]
pub fn rewrite_control_parser(sql: &str) -> String {
    let sql = CONFLICT_TARGET_WHERE.replace_all(sql, "$1$2");
    UNSUPPORTED_LOCKING.replace_all(&sql, "").into_owned()
}

/// What the rewrite step removed from a statement, so later passes can check the
/// rules those clauses stood for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rewritten {
    /// The SQL with unplannable clauses removed, ready for the parser.
    pub sql: String,
    /// The snapshot parameter a lake read pinned (`$snapshot` -> `snapshot`), or
    /// `None` if the statement carried no `AT (VERSION => ..)` clause.
    pub snapshot_param: Option<String>,
    /// Whether pins name different snapshots, which would make one read span
    /// incompatible versions rather than one reproducible snapshot.
    pub snapshot_conflict: bool,
}

/// Remove DuckLake `AT (VERSION => ..)` clauses before planning, recording the
/// snapshot parameter name. The snapshot is spliced into the statement text at
/// emit time, never bound, because DuckLake does not accept a parameter inside
/// `AT (VERSION => ..)`.
///
/// **Every** pin is stripped, not just the first. This was `replace` until a
/// statement joined two pinned relations — the first lake read in the catalog to
/// do so — and the second clause survived into sqlparser, which cannot read
/// `=>`, producing an `[E001] parse error ... Expected: ), found: =>` that
/// pointed at valid SQL. The emit side was already correct: it templates from
/// the original text, so both clauses receive the spliced snapshot.
///
/// The first parameter name is retained for analysis and emission. A different
/// name on any later pin is recorded as a conflict for E006 to reject.
#[must_use]
pub fn rewrite_lake(sql: &str) -> Rewritten {
    let masked = sql_code_mask(sql);
    let mut rewritten = String::with_capacity(sql.len());
    let mut copied = 0;
    let mut snapshot_param = None;
    let mut snapshot_names = std::collections::BTreeSet::new();
    for caps in SNAPSHOT_PIN.captures_iter(&masked) {
        let whole = caps.get(0).expect("a capture has a whole match");
        rewritten.push_str(&sql[copied..whole.start()]);
        copied = whole.end();
        let name = caps
            .get(1)
            .map(|m| m.as_str().trim_start_matches('$').to_string())
            .expect("the snapshot regex captures its parameter");
        snapshot_param.get_or_insert_with(|| name.clone());
        snapshot_names.insert(name);
    }
    if snapshot_param.is_none() {
        return Rewritten {
            sql: sql.to_string(),
            snapshot_param: None,
            snapshot_conflict: false,
        };
    }
    rewritten.push_str(&sql[copied..]);
    Rewritten {
        sql: rewritten,
        snapshot_param,
        snapshot_conflict: snapshot_names.len() > 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_parser_rewrite_preserves_structure_but_not_unsupported_clauses() {
        let sql = "INSERT INTO public.jobs (id) VALUES ($id) \
                   ON CONFLICT (org_id, idempotency_key) WHERE idempotency_key IS NOT NULL \
                   DO UPDATE SET updated_at = now() RETURNING id";
        let rewritten = rewrite_control_parser(sql);
        assert!(!rewritten.contains("WHERE idempotency_key"));
        assert!(rewritten.contains("DO UPDATE SET updated_at = now() RETURNING id"));
        assert_eq!(
            rewrite_control_parser("SELECT id FROM public.jobs FOR UPDATE SKIP LOCKED LIMIT 1"),
            "SELECT id FROM public.jobs LIMIT 1"
        );
        assert_eq!(
            rewrite_control_parser("SELECT id FROM public.datasets FOR NO KEY UPDATE"),
            "SELECT id FROM public.datasets"
        );
        assert_eq!(
            rewrite_control_parser(
                "SELECT id FROM erweb.sessions s JOIN erweb.users u ON u.id = s.user_id FOR SHARE OF s, u"
            ),
            "SELECT id FROM erweb.sessions s JOIN erweb.users u ON u.id = s.user_id"
        );
        assert_eq!(
            rewrite_control_parser(
                "SELECT id FROM erweb.sessions AS s JOIN erweb.users AS u ON u.id = s.user_id FOR SHARE OF s, u LIMIT 1"
            ),
            "SELECT id FROM erweb.sessions AS s JOIN erweb.users AS u ON u.id = s.user_id LIMIT 1"
        );
        assert_eq!(
            rewrite_control_parser("SELECT id FROM public.jobs FOR KEY SHARE NOWAIT LIMIT 1"),
            "SELECT id FROM public.jobs LIMIT 1"
        );
    }

    #[test]
    fn strips_a_named_snapshot_pin() {
        let r = rewrite_lake(
            "SELECT entity_id FROM lake.main.golden_records AT (VERSION => $snapshot) ORDER BY entity_id",
        );
        assert_eq!(r.snapshot_param.as_deref(), Some("snapshot"));
        assert!(!r.sql.contains("AT"));
        assert!(
            r.sql
                .contains("FROM lake.main.golden_records ORDER BY entity_id")
        );
    }

    #[test]
    fn strips_a_literal_snapshot_pin() {
        let r = rewrite_lake("SELECT entity_id FROM lake.main.golden_records AT (VERSION => 42)");
        assert_eq!(r.snapshot_param.as_deref(), Some("42"));
        assert!(!r.sql.contains("VERSION"));
    }

    #[test]
    fn strips_every_pin_not_only_the_first() {
        // The shape that found this: a CTE over one pinned relation joined to a
        // second. With `replace` the trailing clause survived and sqlparser
        // reported a parse error against SQL that was perfectly valid.
        let r = rewrite_lake(
            "WITH latest AS (SELECT id FROM lake.main.profile_runs AT (VERSION => $snapshot)) \
             SELECT c.column_name FROM lake.main.column_profiles AT (VERSION => $snapshot) c \
             JOIN latest ON latest.id = c.profile_run_id",
        );
        assert_eq!(r.snapshot_param.as_deref(), Some("snapshot"));
        assert!(
            !r.sql.contains("VERSION"),
            "a surviving pin reaches the parser as `=>`: {}",
            r.sql
        );
        assert_eq!(
            r.sql.matches("lake.main.").count(),
            2,
            "both relations still referenced"
        );
    }

    #[test]
    fn leaves_a_statement_without_a_pin_unchanged() {
        let sql = "SELECT entity_id FROM lake.main.golden_records";
        let r = rewrite_lake(sql);
        assert_eq!(r.snapshot_param, None);
        assert_eq!(r.sql, sql);
    }

    #[test]
    fn snapshot_shaped_text_in_literals_and_comments_is_not_a_pin() {
        for sql in [
            "SELECT 'AT (VERSION => $snapshot)' AS note FROM lake.main.golden_records",
            "SELECT \"AT (VERSION => $snapshot)\" FROM lake.main.golden_records",
            "SELECT id FROM lake.main.golden_records -- AT (VERSION => $snapshot)",
            "SELECT id FROM lake.main.golden_records /* AT (VERSION => $snapshot) */",
            "SELECT $$AT (VERSION => $snapshot)$$ FROM lake.main.golden_records",
            "SELECT $tag$AT (VERSION => $snapshot)$tag$ FROM lake.main.golden_records",
            r"SELECT E'it\'s AT (VERSION => $snapshot)' FROM lake.main.golden_records",
            "SELECT id FROM lake.main.golden_records /* outer /* AT (VERSION => $snapshot) */ still data */",
            "SELECT $tag9$AT (VERSION => $snapshot)$tag9$ FROM lake.main.golden_records",
        ] {
            let rewritten = rewrite_lake(sql);
            assert_eq!(rewritten.snapshot_param, None, "false pin in {sql}");
            assert_eq!(rewritten.sql, sql, "quoted text changed in {sql}");
        }
    }

    #[test]
    fn a_standard_backslash_string_does_not_hide_a_later_pin() {
        let rewritten = rewrite_lake(
            r"SELECT '\' AS escape, id FROM lake.main.golden_records AT (VERSION => $snapshot)",
        );
        assert_eq!(rewritten.snapshot_param.as_deref(), Some("snapshot"));
        assert!(
            rewritten.sql.contains(r"SELECT '\' AS escape, id"),
            "unexpected rewrite: {:?}",
            rewritten.sql
        );
    }

    #[test]
    fn strips_duckdb_named_arguments_to_positional() {
        assert_eq!(
            strip_named_args("struct_pack(key := a, value := b)"),
            "struct_pack(a, b)"
        );
    }

    #[test]
    fn rewrites_json_casts_to_varchar() {
        assert_eq!(
            rewrite_json_casts("coalesce(m, '{}'::json)"),
            "coalesce(m, '{}'::varchar)"
        );
        assert_eq!(
            rewrite_json_casts("to_json(x)::jsonb"),
            "to_json(x)::varchar"
        );
    }

    #[test]
    fn rewrites_map_subscript_field_access_to_element_at() {
        assert_eq!(
            rewrite_map_subscript("sources[source_system].priority_rank"),
            "element_at(sources, source_system)"
        );
        // Whitespace-tolerant.
        assert_eq!(rewrite_map_subscript("m [ k ] . field"), "element_at(m, k)");
    }

    #[test]
    fn leaves_plain_sql_untouched_by_map_subscript_rewrite() {
        let sql = "select entity_id from lake.main.golden_records";
        assert_eq!(rewrite_map_subscript(sql), sql);
    }

    #[test]
    fn dictionary_rewrite_only_accepts_the_generated_literal_case() {
        let sql = "list_transform(string_split(value, ' '), lambda word: case word when 'O''Way' then 'O''Road' when 'Street' then 'St' else word end)";
        assert_eq!(
            rewrite_dictionary_lambdas(sql),
            "list_transform(string_split(value, ' '))"
        );
        for sql in [
            "select ', lambda word: case word when ''x'' then ''y'' else word end'",
            "list_transform(xs, lambda word: case word when 'x' then secret_column else word end)",
            "list_transform(xs, lambda other: other)",
        ] {
            assert_eq!(rewrite_dictionary_lambdas(sql), sql);
        }
    }
}
