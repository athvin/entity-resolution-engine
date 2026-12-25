//! The query emitter. For each planned statement it writes one typed Rust
//! function into the entity's generated module, namespaced by operation
//! (`golden_record::read::list_page`). Emitting the function is a text transform
//! of the validated `.sql` + its yaml — no planning — so it lives here beside the
//! statement model but needs no DataFusion at emit time.
//!
//! Lake reads run through `duckdb::Statement::query_arrow` and return
//! `arrow::record_batch::RecordBatch`. The snapshot is spliced into the statement
//! text (DuckLake does not accept a parameter inside `AT (VERSION => ..)`); every
//! other parameter is bound positionally as `$1`, `$2`, … in yaml order.

// A text emitter: `push_str(&format!(..))` reads more clearly than threading
// `write!` through every line.
#![allow(clippy::format_push_string)]

use std::collections::BTreeMap;

use er_entity_spec::{ColumnType, Entity, Store};
use regex::Regex;

use crate::rewrite::{rewrite_lake, sql_code_mask};
use crate::statement::{LoadedStatement, Operation, ReturnColumn, Returns, StatementParam};

/// The Rust argument type for a declared parameter (references for strings).
fn param_arg_type(param: &StatementParam) -> String {
    let base = match param.param_type {
        ColumnType::Varchar => "&str",
        // A JSON parameter binds as jsonb (tokio_postgres) / JSON value, not text.
        ColumnType::Json => "&::serde_json::Value",
        ColumnType::Bigint => "i64",
        ColumnType::Double => "f64",
        ColumnType::Boolean => "bool",
        ColumnType::Date => "::chrono::NaiveDate",
        ColumnType::Timestamp => "::chrono::DateTime<::chrono::Utc>",
        ColumnType::ListVarchar => "&[String]",
    };
    if param.nullable {
        format!("Option<{base}>")
    } else {
        base.to_string()
    }
}

fn snapshot_marker(sql: &str) -> String {
    let mut marker = "{snapshot}".to_string();
    while sql.contains(&marker) {
        marker.insert(marker.len() - 1, '_');
    }
    marker
}

/// Rewrite code `$name` placeholders for the generated function while leaving
/// parameter-shaped text in literals, quoted identifiers, and comments intact.
fn build_sql_template(sql: &str, snapshot: Option<&str>, bound: &[&StatementParam]) -> String {
    let mut replacements = BTreeMap::new();
    if let Some(snapshot) = snapshot {
        replacements.insert(snapshot, snapshot_marker(sql));
    }
    for (index, param) in bound.iter().enumerate() {
        replacements.insert(param.name.as_str(), format!("${}", index + 1));
    }

    let masked = sql_code_mask(sql);
    let placeholder = Regex::new(r"\$([A-Za-z_]\w*)").unwrap();
    let mut out = String::with_capacity(sql.len());
    let mut copied = 0;
    for caps in placeholder.captures_iter(&masked) {
        let Some(replacement) = replacements.get(&caps[1]) else {
            continue;
        };
        let whole = caps.get(0).expect("a capture has a whole match");
        out.push_str(&sql[copied..whole.start()]);
        out.push_str(replacement);
        copied = whole.end();
    }
    out.push_str(&sql[copied..]);
    out
}

pub(crate) fn snapshot_substitution(stmt: &LoadedStatement) -> Option<(String, String)> {
    let param = rewrite_lake(&stmt.sql)
        .snapshot_param
        .filter(|name| name.chars().next().is_some_and(char::is_alphabetic))?;
    let marker = snapshot_marker(&stmt.sql);
    Some((param, marker))
}

/// The exact positional SQL template the generated function prepares. Lake
/// snapshot parameters stay as a splice marker; every other parameter follows
/// declaration order.
#[must_use]
pub fn normalized_sql(stmt: &LoadedStatement, store: Store) -> String {
    match store {
        Store::Postgres => {
            let bound: Vec<&StatementParam> = stmt.params.iter().collect();
            build_sql_template(&stmt.sql, None, &bound)
        }
        Store::Duckdb => {
            let splice = snapshot_substitution(stmt);
            let bound: Vec<&StatementParam> = stmt
                .params
                .iter()
                .filter(|param| Some(&param.name) != splice.as_ref().map(|s| &s.0))
                .collect();
            build_sql_template(&stmt.sql, splice.as_ref().map(|s| s.0.as_str()), &bound)
        }
    }
}

/// Escape a SQL template for embedding in a Rust string literal.
fn rust_string_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Emit the statement span's construction line.
///
/// This is the one place a span is written for all 218 declared statements, and
/// the reason the emitters are the right seam: the statement's identity — the
/// `(entity, folder, stem)` triple that names its `.sql` file — is already in
/// scope here, so every statement is attributed by construction. A statement
/// added tomorrow is attributed without anyone remembering to.
///
/// The span takes no parameter values. `er_span::sql_span`'s signature has
/// nowhere to put one, which is how §10.4's rule ("identifiers and counts,
/// never attribute values") becomes a property rather than a convention — in a
/// deduplication engine the bind values are the payload.
///
/// Costs nothing when no subscriber is listening: a span with no events emits
/// no log line, so this adds context rather than volume. It becomes a real
/// exported span once there is an exporter.
fn push_statement_span(out: &mut String, store: &str, stmt: &LoadedStatement, relation: &str) {
    out.push_str(&format!(
        "        let __span = ::er_span::sql_span(\n            \
         ::er_span::Store::{store},\n            \
         \"{entity}\",\n            \"{folder}\",\n            \"{stem}\",\n            \
         \"{relation}\",\n            SQL,\n        );\n",
        entity = stmt.entity,
        folder = stmt.operation.folder(),
        stem = stmt
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("query"),
    ));
}

/// The shared skeleton of a lake read function: its name, argument list, bind
/// list, escaped SQL template, and the snapshot splice parameter (if the
/// statement pins one by name — a `pin: live` read or a literal pin has none).
struct LakeReadParts {
    fn_name: String,
    args: String,
    bind_list: String,
    escaped: String,
    /// The `$name` of the snapshot pin to splice, when the pin is a parameter.
    splice: Option<String>,
    /// A marker absent from the source SQL, so runtime splicing cannot alter data.
    splice_marker: Option<String>,
}

fn lake_read_parts(stmt: &LoadedStatement) -> LakeReadParts {
    let fn_name = stmt
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("query")
        .to_string();

    // The snapshot parameter (spliced) is identified by the AT-version rewrite;
    // a literal pin (`AT (VERSION => 42)`) is left verbatim in the SQL. Every
    // other declared parameter is bound.
    let substitution = snapshot_substitution(stmt);
    let splice = substitution.as_ref().map(|s| s.0.clone());
    let bound: Vec<&StatementParam> = stmt
        .params
        .iter()
        .filter(|p| Some(&p.name) != substitution.as_ref().map(|s| &s.0))
        .collect();

    let template = normalized_sql(stmt, Store::Duckdb);
    let escaped = rust_string_escape(&template);

    // Arguments: the connection, then every declared parameter in yaml order.
    let mut args = String::from("    conn: &::duckdb::Connection,\n");
    for param in &stmt.params {
        args.push_str(&format!("    {}: {},\n", param.name, param_arg_type(param)));
    }

    let bind_list = bound
        .iter()
        .map(|p| p.name.clone())
        .collect::<Vec<_>>()
        .join(", ");

    let splice_marker = substitution.map(|s| s.1);
    LakeReadParts {
        fn_name,
        args,
        bind_list,
        escaped,
        splice,
        splice_marker,
    }
}

/// Emit the statement's prepare + `query_arrow` body lines: the snapshot splice
/// (when the pin is a parameter) and the positional binds.
fn push_lake_query_body(
    out: &mut String,
    parts: &LakeReadParts,
    stmt: &LoadedStatement,
    relation: &str,
) {
    out.push_str(&format!(
        "        const SQL: &str = \"{}\";\n",
        parts.escaped
    ));
    push_statement_span(out, "Lake", stmt, relation);
    out.push_str("        let __entered = __span.enter();\n");
    // `db.query.text` always carries the TEMPLATE, never the spliced copy: a
    // snapshot version interpolated into the text would make the attribute
    // unique per call, which is the attribute-cardinality mistake rather than
    // the metric one but just as expensive in a span store.
    if let (Some(name), Some(marker)) = (&parts.splice, &parts.splice_marker) {
        let marker = rust_string_escape(marker);
        out.push_str(&format!(
            "        let sql = SQL.replace(\"{marker}\", &{name}.to_string());\n"
        ));
        out.push_str("        let mut stmt = ::er_span::check(&__span, conn.prepare(&sql))?;\n");
    } else {
        out.push_str("        let mut stmt = ::er_span::check(&__span, conn.prepare(SQL))?;\n");
    }
    out.push_str(&format!(
        "        let batches = ::er_span::check(&__span, stmt.query_arrow(::duckdb::params![{}]))?\n            .collect::<Vec<_>>();\n",
        parts.bind_list
    ));
    out.push_str(
        "        ::er_span::rows(&__span, batches.iter().map(|b| b.num_rows() as u64).sum());\n",
    );
    out.push_str("        drop(__entered);\n");
}

/// Emit one `returns: entity` lake read function returning `Vec<RecordBatch>`
/// (the Arrow-wire path).
fn emit_lake_read_fn(entity: &Entity, stmt: &LoadedStatement) -> String {
    let parts = lake_read_parts(stmt);
    let mut out = String::new();
    out.push_str(&format!(
        "    /// {}\n",
        stmt.description.replace(['\n', '\r'], " ").trim()
    ));
    out.push_str(&format!(
        "    pub fn {}(\n{}    ) -> ::duckdb::Result<Vec<::arrow::record_batch::RecordBatch>> {{\n",
        parts.fn_name, parts.args
    ));
    push_lake_query_body(&mut out, &parts, stmt, &entity.relation);
    out.push_str("        Ok(batches)\n");
    out.push_str("    }\n");
    out.push_str(&emit_executor_read(entity, stmt, &parts));
    out
}

/// Additive execution path: existing embedded signatures remain unchanged.
fn emit_executor_read(entity: &Entity, stmt: &LoadedStatement, parts: &LakeReadParts) -> String {
    let mut out = String::new();
    let args = parts
        .args
        .replace("conn: &::duckdb::Connection", "executor: &E");
    out.push_str(&format!("    /// Backend-independent Arrow read with the same snapshot and bindings.\n    pub fn {}_with_executor<E: crate::execution::Executor>(\n{}    ) -> Result<Vec<::arrow::record_batch::RecordBatch>, E::Error> {{\n", parts.fn_name, args));
    out.push_str(&format!(
        "        const SQL: &str = \"{}\";\n",
        parts.escaped
    ));
    push_statement_span(&mut out, "Lake", stmt, &entity.relation);
    out.push_str("        let __entered = __span.enter();\n");
    if let (Some(name), Some(marker)) = (&parts.splice, &parts.splice_marker) {
        let marker = rust_string_escape(marker);
        out.push_str(&format!(
            "        let sql = SQL.replace(\"{marker}\", &{name}.to_string());\n"
        ));
    } else {
        out.push_str("        let sql = SQL;\n");
    }
    let binds = stmt
        .params
        .iter()
        .filter(|p| Some(&p.name) != parts.splice.as_ref())
        .map(parameter_expr)
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&format!(
        "        let batches = ::er_span::check(&__span, executor.query(&sql, &[{binds}]))?;\n"
    ));
    out.push_str("        ::er_span::rows(&__span, batches.iter().map(|b| b.num_rows() as u64).sum());\n        drop(__entered);\n        Ok(batches)\n    }\n");
    out
}

fn parameter_expr(param: &StatementParam) -> String {
    let value = if param.nullable { "value" } else { &param.name };
    let expression = match param.param_type {
        ColumnType::Varchar => format!("Text({value}.to_owned())"),
        ColumnType::Json | ColumnType::Date => format!("Text({value}.to_string())"),
        ColumnType::Timestamp => format!("Text({value}.to_rfc3339())"),
        ColumnType::Bigint => format!("Bigint({value})"),
        ColumnType::Double => format!("Double({value})"),
        ColumnType::Boolean => format!("Boolean({value})"),
        ColumnType::ListVarchar => format!("ListVarchar({value}.to_vec())"),
    };
    let expression = format!("crate::execution::Parameter::{expression}");
    if param.nullable {
        format!(
            "{}.map_or(crate::execution::Parameter::Null, |value| {expression})",
            param.name
        )
    } else {
        expression
    }
}

/// The `::arrow::datatypes::DataType` constructor expression for a declared
/// returns column (fully qualified — the generated module has no `use`s). Mirrors
/// er-entity-gen's `arrow_data_type` map; the cross-test in er-entities'
/// `row_extract` holds the two together against a real DuckDB.
fn arrow_type_expr(col_type: ColumnType) -> &'static str {
    match col_type {
        // JSON crosses the Arrow boundary as text; `from_batches` parses it.
        ColumnType::Varchar | ColumnType::Json => "::arrow::datatypes::DataType::Utf8",
        ColumnType::Bigint => "::arrow::datatypes::DataType::Int64",
        ColumnType::Double => "::arrow::datatypes::DataType::Float64",
        ColumnType::Boolean => "::arrow::datatypes::DataType::Boolean",
        ColumnType::Date => "::arrow::datatypes::DataType::Date32",
        ColumnType::Timestamp => {
            "::arrow::datatypes::DataType::Timestamp(::arrow::datatypes::TimeUnit::Microsecond, None)"
        }
        ColumnType::ListVarchar => {
            "::arrow::datatypes::DataType::List(::std::sync::Arc::new(::arrow::datatypes::Field::new(\"item\", ::arrow::datatypes::DataType::Utf8, true)))"
        }
    }
}

/// The Arrow array type a declared returns column downcasts to.
fn arrow_array_type(col_type: ColumnType) -> &'static str {
    match col_type {
        ColumnType::Varchar | ColumnType::Json => "::arrow::array::StringArray",
        ColumnType::Bigint => "::arrow::array::Int64Array",
        ColumnType::Double => "::arrow::array::Float64Array",
        ColumnType::Boolean => "::arrow::array::BooleanArray",
        ColumnType::Date => "::arrow::array::Date32Array",
        ColumnType::Timestamp => "::arrow::array::TimestampMicrosecondArray",
        ColumnType::ListVarchar => "::arrow::array::ListArray",
    }
}

/// The Rust field type for a declared returns column (owned values, `Option` when
/// nullable), matching the entity-struct field map.
fn row_field_type(col: &ReturnColumn) -> String {
    let base = col.col_type.rust_type();
    if col.nullable {
        format!("Option<{base}>")
    } else {
        base.to_string()
    }
}

/// The per-row extraction expression for a declared returns column: the matching
/// `crate::batch` helper, wrapped in `req` when the column is non-null. `json` and
/// `list<varchar>` extraction is fallible on its own (malformed JSON, NULL list
/// element), hence the `?`.
fn row_extract_expr(col: &ReturnColumn, var: &str) -> String {
    let name = &col.name;
    let opt = match col.col_type {
        ColumnType::Varchar => format!("crate::batch::opt_str({var}, i)"),
        ColumnType::Bigint => format!("crate::batch::opt_i64({var}, i)"),
        ColumnType::Double => format!("crate::batch::opt_f64({var}, i)"),
        ColumnType::Boolean => format!("crate::batch::opt_bool({var}, i)"),
        ColumnType::Date => format!("crate::batch::opt_date({var}, i)"),
        ColumnType::Timestamp => format!("crate::batch::opt_ts({var}, i)"),
        ColumnType::Json => format!("crate::batch::opt_json({var}, i, \"{name}\")?"),
        ColumnType::ListVarchar => format!("crate::batch::opt_list_str({var}, i, \"{name}\")?"),
    };
    if col.nullable {
        opt
    } else {
        format!("crate::batch::req({opt}, \"{name}\", i)?")
    }
}

/// Emit one `returns: columns` lake read: the bespoke typed row struct (declared
/// result schema compiled in, `from_batches` conversion that errors — never
/// panics — on any shape/type/null violation) and the query function returning
/// `Vec<Row>`.
fn emit_lake_read_rows_fn(
    entity: &Entity,
    stmt: &LoadedStatement,
    cols: &[ReturnColumn],
) -> String {
    let parts = lake_read_parts(stmt);
    let struct_name = format!("{}Row", to_pascal_case(&parts.fn_name));
    let description = stmt.description.replace(['\n', '\r'], " ");
    let description = description.trim();

    let mut out = String::new();

    // The row struct.
    out.push_str(&format!(
        "    /// One row of `{}`: {description}\n",
        parts.fn_name
    ));
    out.push_str(
        "    #[derive(Debug, Clone, PartialEq, ::serde::Serialize, ::utoipa::ToSchema)]\n",
    );
    out.push_str(&format!("    pub struct {struct_name} {{\n"));
    for col in cols {
        // Timestamp fields serialize the way DuckDB's `to_json` renders them, so
        // migrated JSON endpoints are byte-compatible with what they replace.
        if col.col_type == ColumnType::Timestamp {
            let ser = if col.nullable {
                "ser_duckdb_timestamp_opt"
            } else {
                "ser_duckdb_timestamp"
            };
            out.push_str(&format!(
                "        #[serde(serialize_with = \"crate::batch::{ser}\")]\n"
            ));
        }
        out.push_str(&format!(
            "        pub {}: {},\n",
            col.name,
            row_field_type(col)
        ));
    }
    out.push_str("    }\n\n");

    // expected_fields + from_batches.
    out.push_str(&format!("    impl {struct_name} {{\n"));
    out.push_str("        /// The declared result schema, the compiled-in expected shape.\n");
    out.push_str("        #[must_use]\n");
    out.push_str(
        "        pub fn expected_fields() -> Vec<(&'static str, ::arrow::datatypes::DataType)> {\n",
    );
    out.push_str("            vec![\n");
    for col in cols {
        out.push_str(&format!(
            "                (\"{}\", {}),\n",
            col.name,
            arrow_type_expr(col.col_type)
        ));
    }
    out.push_str("            ]\n        }\n\n");

    out.push_str("        /// Convert Arrow batches to typed rows; any shape, type or null\n");
    out.push_str("        /// violation is an `Err`, never a panic.\n");
    out.push_str(
        "        pub fn from_batches(\n            batches: &[::arrow::record_batch::RecordBatch],\n        ) -> ::duckdb::Result<Vec<Self>> {\n",
    );
    out.push_str("            let expected = Self::expected_fields();\n");
    out.push_str("            let mut out = Vec::new();\n");
    out.push_str("            for batch in batches {\n");
    out.push_str("                crate::batch::check_columns(batch, &expected)?;\n");
    for (i, col) in cols.iter().enumerate() {
        out.push_str(&format!(
            "                let c{i}: &{} = crate::batch::col(batch, {i}, \"{}\")?;\n",
            arrow_array_type(col.col_type),
            col.name
        ));
    }
    out.push_str("                for i in 0..batch.num_rows() {\n");
    out.push_str("                    out.push(Self {\n");
    for (i, col) in cols.iter().enumerate() {
        out.push_str(&format!(
            "                        {}: {},\n",
            col.name,
            row_extract_expr(col, &format!("c{i}"))
        ));
    }
    out.push_str("                    });\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("            Ok(out)\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");

    // The query function.
    out.push_str(&format!("    /// {description}\n"));
    out.push_str(&format!(
        "    pub fn {}(\n{}    ) -> ::duckdb::Result<Vec<{struct_name}>> {{\n",
        parts.fn_name, parts.args
    ));
    push_lake_query_body(&mut out, &parts, stmt, &entity.relation);
    out.push_str(&format!("        {struct_name}::from_batches(&batches)\n"));
    out.push_str("    }\n");
    out
}

/// Emit one lake write function returning the affected-row count. No snapshot pin
/// (E006 is a read rule); every declared parameter binds positionally. Timestamps
/// and JSON cross as text with an explicit `::timestamp` / `::json` cast in the
/// statement SQL, matching the engine's string-typed logical timestamps.
fn emit_lake_write_fn(entity: &Entity, stmt: &LoadedStatement) -> String {
    let fn_name = stmt
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("query");
    let bound: Vec<&StatementParam> = stmt.params.iter().collect();
    let template = normalized_sql(stmt, Store::Duckdb);
    let escaped = rust_string_escape(&template);

    let mut args = String::from("    conn: &::duckdb::Connection,\n");
    for param in &stmt.params {
        args.push_str(&format!("    {}: {},\n", param.name, param_arg_type(param)));
    }
    let bind_list = bound
        .iter()
        .map(|p| p.name.clone())
        .collect::<Vec<_>>()
        .join(", ");

    let mut out = String::new();
    out.push_str(&format!(
        "    /// {}\n",
        stmt.description.replace(['\n', '\r'], " ").trim()
    ));
    out.push_str(&format!(
        "    pub fn {fn_name}(\n{args}    ) -> ::duckdb::Result<usize> {{\n"
    ));
    out.push_str(&format!("        const SQL: &str = \"{escaped}\";\n"));
    push_statement_span(&mut out, "Lake", stmt, &entity.relation);
    out.push_str("        let __entered = __span.enter();\n");
    out.push_str(&format!(
        "        let __n = ::er_span::check(&__span, conn.execute(SQL, ::duckdb::params![{bind_list}]))?;\n"
    ));
    out.push_str("        ::er_span::rows(&__span, __n as u64);\n");
    out.push_str("        drop(__entered);\n");
    out.push_str("        Ok(__n)\n");
    out.push_str("    }\n");
    out
}

/// `snake_case` -> `PascalCase`, matching the generated struct name in er-entity-gen.
fn to_pascal_case(name: &str) -> String {
    name.split(['_', '-'])
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// Emit one control-plane function. A statement that returns the entity (a read,
/// or a write with `RETURNING`) runs `client.query` and maps each
/// `tokio_postgres::Row` into the entity struct by column name, returning
/// `Vec<Entity>`. A `returns: none` write runs `client.execute` and returns the
/// affected-row count. Every declared parameter is bound positionally as `$1`,
/// `$2`, … in yaml order; the real SQL (incl. RETURNING / ON CONFLICT / FOR
/// UPDATE) is run verbatim.
fn emit_control_fn(entity: &Entity, stmt: &LoadedStatement) -> String {
    let fn_name = stmt
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("query");
    let bound: Vec<&StatementParam> = stmt.params.iter().collect();
    let template = normalized_sql(stmt, Store::Postgres);
    let escaped = rust_string_escape(&template);

    // `GenericClient` rather than `Client`: it is implemented by both `Client`
    // and `Transaction`, so a composed decision (archive one row, insert its
    // successor) can run two generated statements in one transaction.
    let mut args = String::from("    client: &impl ::tokio_postgres::GenericClient,\n");
    for param in &stmt.params {
        args.push_str(&format!("    {}: {},\n", param.name, param_arg_type(param)));
    }
    let bind_list = bound
        .iter()
        .map(|p| format!("&{}", p.name))
        .collect::<Vec<_>>()
        .join(", ");

    let mut out = String::new();
    out.push_str(&format!(
        "    /// {}\n",
        stmt.description.replace(['\n', '\r'], " ").trim()
    ));

    if stmt.returns == Returns::None {
        // A write with no result rows: return the affected-row count.
        out.push_str(&format!(
            "    pub async fn {fn_name}(\n{args}    ) -> ::std::result::Result<u64, ::tokio_postgres::Error> {{\n"
        ));
        out.push_str(&format!("        const SQL: &str = \"{escaped}\";\n"));
        push_statement_span(&mut out, "Control", stmt, &entity.relation);
        out.push_str(&format!(
            "        let __result = ::er_span::instrument(&__span, client.execute(SQL, &[{bind_list}])).await;\n        let __entered = __span.enter();\n        let __n = ::er_span::check(&__span, __result)?;\n        ::er_span::rows(&__span, __n);\n        Ok(__n)\n"
        ));
        out.push_str("    }\n");
        return out;
    }

    let result = control_result(entity, stmt, &mut out);
    let row_type = result.row_type();
    out.push_str(&format!(
        "    pub async fn {fn_name}(\n{args}    ) -> ::std::result::Result<Vec<{row_type}>, ::tokio_postgres::Error> {{\n"
    ));
    out.push_str(&format!("        const SQL: &str = \"{escaped}\";\n"));
    push_statement_span(&mut out, "Control", stmt, &entity.relation);
    out.push_str(&format!(
        "        let __result = ::er_span::instrument(&__span, client.query(SQL, &[{bind_list}])).await;\n        let __entered = __span.enter();\n        let rows = ::er_span::check(&__span, __result)?;\n        ::er_span::rows(&__span, rows.len() as u64);\n"
    ));
    match &result {
        ControlResult::Entity(row_type) => out.push_str(&format!(
            "        let decoded = rows.iter().map(|row| {row_type}::from_postgres_row(row)).collect();\n        ::er_span::check(&__span, decoded)\n"
        )),
        ControlResult::Columns { row_type, field_map } => out.push_str(&format!(
            "        let decoded = rows.iter().map(|row| Ok({row_type} {{\n{field_map}\n        }})).collect();\n        ::er_span::check(&__span, decoded)\n"
        )),
    }
    out.push_str("    }\n");
    out
}

enum ControlResult {
    Entity(String),
    Columns { row_type: String, field_map: String },
}

impl ControlResult {
    fn row_type(&self) -> &str {
        match self {
            Self::Entity(row_type) | Self::Columns { row_type, .. } => row_type,
        }
    }
}

/// Result shape for a control statement, sharing parameter binding and spans.
fn control_result(entity: &Entity, stmt: &LoadedStatement, out: &mut String) -> ControlResult {
    if let Returns::Columns(cols) = &stmt.returns {
        let stem = stmt
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("query");
        let name = format!("{}Row", to_pascal_case(stem));
        out.push_str("    #[derive(Debug, Clone, PartialEq, ::serde::Serialize)]\n");
        out.push_str(&format!("    pub struct {name} {{\n"));
        for col in cols {
            out.push_str(&format!(
                "        pub {}: {},\n",
                col.name,
                row_field_type(col)
            ));
        }
        out.push_str("    }\n\n");
        let fields = cols
            .iter()
            .map(|c| format!("                {}: row.try_get(\"{}\")?,", c.name, c.name))
            .collect::<Vec<_>>()
            .join("\n");
        ControlResult::Columns {
            row_type: name,
            field_map: fields,
        }
    } else {
        ControlResult::Entity(format!("super::{}", to_pascal_case(&entity.name)))
    }
}

/// Emit the `pub mod <op> { .. }` query modules for an entity, grouping its read
/// statements by operation: lake reads return Arrow `RecordBatch` via DuckDB,
/// control reads map `tokio_postgres::Row` into the entity struct. Writes land
/// with the control-plane rewrite (3c). Returns `None` when the entity has no
/// emitted statements. The text is appended to the entity's generated module.
#[must_use]
pub fn emit_query_modules(entity: &Entity, statements: &[LoadedStatement]) -> Option<String> {
    let mut by_op: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for stmt in statements {
        if stmt.entity != entity.name {
            continue;
        }
        let f = if entity.has_store(Store::Duckdb) {
            // Lake: a `returns: entity` read returns Arrow batches (the Arrow-wire
            // path); a `returns: columns` read returns the bespoke typed rows;
            // writes (INSERT/UPDATE/DELETE/MERGE under their folders, `returns:
            // none`) return the affected-row count. A lake write that claims to
            // return rows has no emitter — loudly unsupported rather than
            // silently skipped.
            match (stmt.operation, &stmt.returns) {
                (Operation::Read, Returns::Columns(cols)) => {
                    emit_lake_read_rows_fn(entity, stmt, cols)
                }
                (Operation::Read, Returns::Entity) => emit_lake_read_fn(entity, stmt),
                (Operation::Read, Returns::None) => {
                    unreachable!("rejected at load: a read cannot return none")
                }
                (_, Returns::None) => emit_lake_write_fn(entity, stmt),
                _ => panic!(
                    "{}: a lake write must declare `returns: none` (RETURNING is not emitted for the lake)",
                    stmt.path.display()
                ),
            }
        } else if entity.has_store(Store::Postgres) {
            // Control: reads and writes (create/update/delete), including
            // RETURNING. Typed projections are supported for reads only.
            assert!(
                stmt.operation == Operation::Read || !matches!(stmt.returns, Returns::Columns(_)),
                "{}: typed columns are supported only for reads",
                stmt.path.display()
            );
            emit_control_fn(entity, stmt)
        } else {
            continue;
        };
        by_op.entry(stmt.operation.folder()).or_default().push(f);
    }
    if by_op.is_empty() {
        return None;
    }

    let mut out = String::new();
    for (op, fns) in by_op {
        out.push_str(&format!("\npub mod {op} {{\n"));
        out.push_str("    //! @generated query functions for this entity + operation.\n");
        for (i, f) in fns.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(f);
        }
        out.push_str("}\n");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statement::load_statements;
    use er_entity_spec::Catalog;
    use std::path::PathBuf;

    fn entities_dir() -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities"))
    }

    #[test]
    fn emits_job_control_read_module() {
        let cat = Catalog::load_dir(entities_dir()).unwrap();
        let stmts = load_statements(&entities_dir(), &cat).unwrap();
        let entity = cat.by_name("job").unwrap();
        let module = emit_query_modules(entity, &stmts).expect("job has reads");

        assert!(module.contains("pub mod read {"));
        assert!(module.contains("pub async fn by_id("));
        assert!(module.contains("pub async fn list("));
        assert!(module.contains("client: &impl ::tokio_postgres::GenericClient"));
        assert!(
            module.contains("-> ::std::result::Result<Vec<super::Job>, ::tokio_postgres::Error>")
        );
        // Full entity rows use the generated fallible decoder; params bind positionally.
        assert!(module.contains("rows.iter().map(|row| super::Job::from_postgres_row(row))"));
        assert!(!module.contains("row.get("));
        assert!(module.contains("WHERE org_id = $1 AND id = $2"));
        // Instrumented: the await goes through `instrument`, never `.enter()`,
        // because a span guard held across an await attributes other tasks'
        // work to this span.
        assert!(module.contains(
            "::er_span::instrument(&__span, client.query(SQL, &[&org_id, &job_id])).await"
        ));
        assert!(
            !module.contains("let _entered = __span.enter();\n        let rows = client.query"),
            "the async path must not hold a span guard across .await"
        );
        // The statement identity, from the (entity, folder, stem) triple.
        assert!(module.contains("::er_span::Store::Control"));
        assert!(module.contains("\"job\",\n            \"read\",\n            \"by_id\","));
        assert!(
            module.contains("\"jobs\","),
            "the declared relation rides the span"
        );
    }

    #[test]
    fn emits_job_control_write_modules() {
        let cat = Catalog::load_dir(entities_dir()).unwrap();
        let stmts = load_statements(&entities_dir(), &cat).unwrap();
        let entity = cat.by_name("job").unwrap();
        let module = emit_query_modules(entity, &stmts).expect("job has statements");

        // create: enqueue returns the entity via RETURNING (query), jsonb param typed.
        assert!(module.contains("pub mod create {"));
        assert!(module.contains("pub async fn enqueue("));
        assert!(module.contains("params: Option<&::serde_json::Value>"));
        assert!(module.contains("ON CONFLICT"));
        // update: claim returns the entity; mark returns none -> execute -> u64.
        assert!(module.contains("pub mod update {"));
        assert!(module.contains("pub async fn claim("));
        assert!(module.contains("pub async fn mark("));
        assert!(module.contains("-> ::std::result::Result<u64, ::tokio_postgres::Error>"));
        assert!(module.contains("::er_span::instrument(&__span, client.execute(SQL,"));
    }

    #[test]
    fn emits_run_lake_write_module() {
        let cat = Catalog::load_dir(entities_dir()).unwrap();
        let stmts = load_statements(&entities_dir(), &cat).unwrap();
        let entity = cat.by_name("run").unwrap();
        let module = emit_query_modules(entity, &stmts).expect("run has writes");

        // A lake write binds positionally on the DuckDB connection and returns
        // the affected-row count; no snapshot splice on a write.
        assert!(module.contains("pub mod create {"));
        assert!(module.contains("pub fn start("));
        assert!(module.contains("conn: &::duckdb::Connection"));
        assert!(module.contains("-> ::duckdb::Result<usize>"));
        assert!(module.contains("conn.execute(SQL, ::duckdb::params!["));
        assert!(module.contains("VALUES ($1, $2, $3, 'running', $4::timestamp"));
        // No snapshot splice in the WRITE modules (`run` also has a read now,
        // which legitimately splices; modules emit in folder order, read first).
        let writes_start = module.find("pub mod update {").expect("update module");
        let create_module = &module[module.find("pub mod create {").expect("create module")
            ..module.find("pub mod read {").unwrap_or(writes_start)];
        assert!(!create_module.contains("{snapshot}"));
        assert!(!module[writes_start..].contains("{snapshot}"));
        assert!(module.contains("pub fn finish("));
    }

    /// The real `entity_membership` entity, which `columns_stmt`'s statements
    /// claim to belong to. Loaded from the catalog rather than hand-built so the
    /// relation the span records is the declared one.
    fn membership_entity() -> Entity {
        Catalog::load_dir(entities_dir())
            .unwrap()
            .by_name("entity_membership")
            .expect("entity_membership is declared")
            .clone()
    }

    fn columns_stmt(
        sql: &str,
        params: Vec<StatementParam>,
        cols: Vec<ReturnColumn>,
    ) -> LoadedStatement {
        LoadedStatement {
            entity: "entity_membership".to_string(),
            operation: Operation::Read,
            description: "test".to_string(),
            params,
            returns: Returns::Columns(cols),
            mode: crate::Mode::Full,
            reads: vec![],
            pin: crate::Pin::Snapshot,
            pin_reason: String::new(),
            scope: None,
            scope_reason: String::new(),
            sql: sql.to_string(),
            path: std::path::PathBuf::from("entities/entity_membership/read/test.sql"),
        }
    }

    fn varchar_col(name: &str, nullable: bool) -> ReturnColumn {
        ReturnColumn {
            name: name.to_string(),
            col_type: ColumnType::Varchar,
            nullable,
        }
    }

    #[test]
    fn emits_member_keys_rows_module() {
        let cat = Catalog::load_dir(entities_dir()).unwrap();
        let stmts = load_statements(&entities_dir(), &cat).unwrap();
        let entity = cat.by_name("entity_membership").unwrap();
        let module = emit_query_modules(entity, &stmts).expect("entity_membership has statements");

        // The bespoke row struct with the declared non-null field, serde + utoipa.
        assert!(module.contains("pub struct MemberKeysRow {"));
        assert!(module.contains("pub record_key: String,"));
        assert!(module.contains("::serde::Serialize, ::utoipa::ToSchema"));
        // The compiled-in expected shape and the fallible conversion.
        assert!(module.contains("pub fn expected_fields()"));
        assert!(module.contains("(\"record_key\", ::arrow::datatypes::DataType::Utf8)"));
        assert!(module.contains("crate::batch::check_columns(batch, &expected)?;"));
        assert!(
            module.contains("crate::batch::req(crate::batch::opt_str(c0, i), \"record_key\", i)?")
        );
        // The query fn returns typed rows; the snapshot splices, entity_id binds.
        assert!(module.contains("-> ::duckdb::Result<Vec<MemberKeysRow>>"));
        assert!(module.contains("let sql = SQL.replace(\"{snapshot}\", &snapshot.to_string());"));
        assert!(module.contains("params![entity_id]"));
    }

    #[test]
    fn a_live_read_emits_no_snapshot_splice() {
        let stmt = columns_stmt(
            "SELECT record_key FROM lake.main.entity_membership WHERE entity_id = $entity_id",
            vec![StatementParam {
                name: "entity_id".to_string(),
                param_type: ColumnType::Varchar,
                nullable: false,
            }],
            vec![varchar_col("record_key", false)],
        );
        let f = emit_lake_read_rows_fn(
            &membership_entity(),
            &stmt,
            &[varchar_col("record_key", false)],
        );
        assert!(!f.contains("{snapshot}"), "no splice marker: {f}");
        assert!(
            f.contains("::er_span::check(&__span, conn.prepare(SQL))?"),
            "prepares the const: {f}"
        );
        assert!(f.contains("params![entity_id]"));
    }

    #[test]
    fn a_custom_pin_name_is_spliced_by_its_own_name() {
        let stmt = columns_stmt(
            "SELECT record_key FROM lake.main.entity_membership AT (VERSION => $snap)",
            vec![StatementParam {
                name: "snap".to_string(),
                param_type: ColumnType::Bigint,
                nullable: false,
            }],
            vec![varchar_col("record_key", true)],
        );
        let f = emit_lake_read_rows_fn(
            &membership_entity(),
            &stmt,
            &[varchar_col("record_key", true)],
        );
        assert!(
            f.contains("let sql = SQL.replace(\"{snapshot}\", &snap.to_string());"),
            "the splice references the pin's own name: {f}"
        );
        // A nullable column stays Option and skips `req`.
        assert!(f.contains("pub record_key: Option<String>,"));
        assert!(f.contains("record_key: crate::batch::opt_str(c0, i),"));
    }

    #[test]
    fn timestamp_row_fields_serialize_duckdb_style() {
        let cols = vec![
            ReturnColumn {
                name: "created_at".to_string(),
                col_type: ColumnType::Timestamp,
                nullable: false,
            },
            ReturnColumn {
                name: "resolved_at".to_string(),
                col_type: ColumnType::Timestamp,
                nullable: true,
            },
        ];
        let stmt = columns_stmt(
            "SELECT created_at, resolved_at FROM lake.main.entity_membership AT (VERSION => $snapshot)",
            vec![StatementParam {
                name: "snapshot".to_string(),
                param_type: ColumnType::Bigint,
                nullable: false,
            }],
            cols.clone(),
        );
        let f = emit_lake_read_rows_fn(&membership_entity(), &stmt, &cols);
        assert!(
            f.contains(
                "#[serde(serialize_with = \"crate::batch::ser_duckdb_timestamp\")]\n        pub created_at:"
            ),
            "non-null timestamp wires the plain serializer: {f}"
        );
        assert!(
            f.contains(
                "#[serde(serialize_with = \"crate::batch::ser_duckdb_timestamp_opt\")]\n        pub resolved_at:"
            ),
            "nullable timestamp wires the Option serializer: {f}"
        );
    }

    #[test]
    fn a_literal_pin_emits_valid_code_with_the_pin_verbatim() {
        let stmt = columns_stmt(
            "SELECT record_key FROM lake.main.entity_membership AT (VERSION => 42)",
            vec![],
            vec![varchar_col("record_key", true)],
        );
        let f = emit_lake_read_rows_fn(
            &membership_entity(),
            &stmt,
            &[varchar_col("record_key", true)],
        );
        assert!(
            f.contains("AT (VERSION => 42)"),
            "literal pin survives: {f}"
        );
        assert!(!f.contains("{snapshot}"));
        assert!(f.contains("::er_span::check(&__span, conn.prepare(SQL))?"));
    }

    #[test]
    fn emits_golden_record_read_module() {
        let cat = Catalog::load_dir(entities_dir()).unwrap();
        let stmts = load_statements(&entities_dir(), &cat).unwrap();
        let entity = cat.by_name("golden_record").unwrap();
        let module = emit_query_modules(entity, &stmts).expect("golden_record has reads");

        assert!(module.contains("pub mod read {"));
        assert!(module.contains("pub fn list_page("));
        assert!(module.contains("pub fn by_id("));
        // The connection plus every declared parameter, typed.
        assert!(module.contains("conn: &::duckdb::Connection"));
        assert!(module.contains("snapshot: i64"));
        assert!(module.contains("after: Option<&str>"));
        assert!(module.contains("limit: i64"));
        assert!(module.contains("entity_id: &str"));
        // The snapshot is spliced; after/q/limit are bound $1/$2/$3 in order.
        assert!(module.contains("AT (VERSION => {snapshot})"));
        assert!(module.contains("id > $1"));
        assert!(module.contains("LIMIT $3"));
        assert!(module.contains("params![after, q, limit]"));
        // ESCAPE backslash survives as a Rust-escaped literal.
        assert!(module.contains("ESCAPE '\\\\'"));
    }

    #[test]
    fn parameter_shaped_text_in_sql_data_and_comments_is_preserved() {
        let params = [StatementParam {
            name: "entity_id".to_string(),
            param_type: ColumnType::Varchar,
            nullable: false,
        }];
        let bound = params.iter().collect::<Vec<_>>();
        let sql = r#"SELECT $entity_id AS actual,
       '$entity_id' AS literal,
       "$entity_id" AS quoted_identifier,
       $$ $entity_id $$ AS dollar_literal,
       $tag$ $entity_id $tag$ AS tagged_literal
WHERE note = 'it''s $entity_id'
  -- $entity_id in a line comment
  /* $entity_id in a block comment */"#;
        assert_eq!(
            build_sql_template(sql, None, &bound),
            sql.replacen("$entity_id", "$1", 1)
        );
    }

    #[test]
    fn a_literal_snapshot_marker_is_not_spliced() {
        let stmt = columns_stmt(
            "SELECT record_key FROM lake.main.entity_membership AT (VERSION => $snapshot) \
             WHERE record_key = '{snapshot}'",
            vec![StatementParam {
                name: "snapshot".to_string(),
                param_type: ColumnType::Bigint,
                nullable: false,
            }],
            vec![varchar_col("record_key", true)],
        );
        let generated = emit_lake_read_rows_fn(
            &membership_entity(),
            &stmt,
            &[varchar_col("record_key", true)],
        );
        assert!(
            generated.contains("WHERE record_key = '{snapshot}'"),
            "literal marker changed: {generated}"
        );
        assert!(
            generated.contains("SQL.replace(\"{snapshot_}\""),
            "the splice marker must be distinct from source data: {generated}"
        );
    }
}
