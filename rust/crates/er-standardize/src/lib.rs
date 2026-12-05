//! The standardization stage (port of the retired dbt models `stg_records.sql`
//! + `int_std_records.sql`, DesignDoc.md S4.2).
//!
//! `stg_records` projects `raw_records.payload` into the canonical staging shape
//! by applying the [`er_std::sql`] macros per source; `int_std_records` keeps one
//! current row per `(source_system, source_record_id)` (greatest `ingested_at`,
//! tie-broken by `ingest_batch_id DESC`) and drops tombstones. Both are assembled
//! as DuckDB SQL and run through a dedupe-core session; `stg_records` exists only
//! as a CTE inside the `int_std_records` statement, never as a lake relation.

use anyhow::Context as _;
use dedupe_core::session::Session;
use er_config::{Config, SourceSpec};
use er_std::sql::{
    Inline, Share, Staged, address_parse_in, company_name_in, company_name_norm_in,
    company_variants_in, domain_in, domain_norm_in, email_norm_in, lowercase_trim, name_norm_in,
    name_variants_in, null_semantics_in, parse_date_in, phone_e164_in, source_metadata,
};

/// How an arm renders the values its normalizers read more than once (#1429).
///
/// The corpus is standardized `Inline`, the text this stage has always run.
/// Resolve standardizes one record per request, where planning and evaluating
/// every inlined copy was most of the request, so it renders the same
/// normalizers `Staged`: each repeated value computed once, below the
/// projection that reads it. Both come from the same generators, so they
/// cannot drift apart; `staged_standardization_equals_inline` holds them equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rendering {
    Inline,
    Staged,
}

/// One arm's `select` over `raw_table`, filtered to `source`: `projection` read
/// straight from the source rows, or from `staged`'s projections over them.
fn arm_select(projection: &str, raw_table: &str, source: &str, staged: Option<&Staged>) -> String {
    let source = single_quote(source);
    match staged {
        None => {
            format!("select\n    {projection}\nfrom {raw_table}\nwhere source_system = '{source}'")
        }
        Some(staged) => format!(
            "select\n    {projection}\nfrom {}",
            staged.wrap(&format!(
                "(select * from {raw_table} where source_system = '{source}')"
            ))
        ),
    }
}

/// The `int_std_records` payload columns, in S5 order (`record_key` is computed
/// in the final projection and prepended, so it is not in this list).
pub const STD_PAYLOAD: [&str; 22] = [
    "source_system",
    "source_record_id",
    "content_hash",
    "std_version",
    "given_name",
    "family_name",
    "name_variants",
    "email",
    "email_valid",
    "phone_e164",
    "phone_valid",
    "addr_number",
    "addr_street",
    "addr_unit",
    "addr_city",
    "addr_region",
    "addr_postal",
    "birth_date",
    "metadata",
    "updated_at_source",
    "ingest_batch_id",
    "ingested_at",
];

/// The S4.1.1 tombstone sentinel.
const TOMBSTONE_CONTENT_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

fn single_quote(value: &str) -> String {
    value.replace('\'', "''")
}

/// Both standardization projections construct `source:id` after supersession.
/// Reject invalid components here as well as at ingest, because callers can
/// populate a raw relation directly and would otherwise create colliding keys.
fn checked_record_key_sql() -> &'static str {
    "case when source_system is null or source_system = '' or source_system like '%:%' \
     or source_record_id is null or source_record_id = '' or source_record_id like '%:%' \
     then error('source_system and source_record_id must be nonempty and contain no colon') \
     else source_system || ':' || source_record_id end"
}

/// `json_extract_string(payload, '<col>')` — a VARCHAR accessor into the JSON
/// payload. The named-function spelling of `payload ->> '<col>'` (value-identical
/// in DuckDB), so the analyser's plan-vector tests resolve it through the ff
/// json stubs without an operator rewrite.
fn field(col: &str) -> String {
    format!("json_extract_string(payload, '{}')", single_quote(col))
}

/// The keys `source_metadata` excludes: the record-id and updated-at columns,
/// reserved `persona_id`, and every mapped canonical column. Entity-agnostic:
/// `spec.columns.values()` is exactly the mapped canonical source columns for
/// whichever entity type the source belongs to (person nine or Account seven), so
/// a person spec yields the identical set as before — `source_metadata` uses this
/// only as a membership filter, so order does not matter.
fn metadata_excluded(spec: &SourceSpec) -> Vec<String> {
    let mut excluded = vec![
        spec.record_id_column.clone(),
        spec.updated_at_column.clone(),
        "persona_id".to_string(),
    ];
    excluded.extend(spec.columns.values().cloned());
    excluded
}

/// One `stg_records` union arm for a source: projects `raw_records` through the
/// S4.2 macros into the canonical staging shape.
/// Wrap a raw-field expression in the config's cleanse rules for `attribute`.
///
/// Applied to the RAW value, before the normalizers — the normalizers decide
/// what an email or a phone number IS, and feeding them `"  BOB@EXAMPLE.COM "`
/// spends their judgement on noise a cleanse rule removes for free. A rule that
/// ran afterwards would be editing the engine's conclusion rather than its
/// input.
///
/// No rules for an attribute returns the expression untouched, so a config
/// without a `transforms` block produces byte-identical staging SQL — which is
/// what keeps every `std_hashes` golden valid.
fn transformed(config: &Config, attribute: &str, expr: String) -> String {
    transform_steps_sql(config, attribute, &expr)
        .pop()
        .unwrap_or(expr)
}

/// The expression a source column's raw value is read with — the input to an
/// attribute's first cleanse rule (#1615).
#[must_use]
pub fn raw_value_sql(column: &str) -> String {
    field(column)
}

/// Every cleanse rule for `attribute`, applied cumulatively to `expr`: element
/// `i` is the value after rules `0..=i`, so the last element is exactly what
/// standardization feeds the normalizers, and an attribute with no rules gives
/// an empty list (#1615).
///
/// The staging projection reads its input through this same function, which is
/// what lets the transform preview show each rule's output without a second
/// rendering of the rules that could disagree with the stage.
#[must_use]
pub fn transform_steps_sql(config: &Config, attribute: &str, expr: &str) -> Vec<String> {
    let Some(rules) = config.transforms.get(attribute) else {
        return Vec::new();
    };
    let mut acc = expr.to_string();
    rules
        .iter()
        .map(|rule| {
            acc = rule.apply_sql_with_dictionaries(&acc, &config.replacement_dictionaries);
            acc.clone()
        })
        .collect()
}

/// The standardized columns a canonical attribute becomes (#1615): `phone`
/// becomes `phone_e164`, a person's `address_line` is parsed into number,
/// street and unit, and every other attribute keeps its name. Empty for a name
/// that is not a canonical attribute of the entity type.
#[must_use]
pub fn standardized_columns(attribute: &str, account: bool) -> &'static [&'static str] {
    match (account, attribute) {
        (_, "phone") => &["phone_e164"],
        (false, "given_name") => &["given_name"],
        (false, "family_name") => &["family_name"],
        (false, "email") => &["email"],
        (false, "address_line") => &["addr_number", "addr_street", "addr_unit"],
        (false, "birth_date") => &["birth_date"],
        (true, "company_name") => &["company_name"],
        (true, "domain") => &["domain"],
        (true, "addr_street") => &["addr_street"],
        (_, "addr_city") => &["addr_city"],
        (_, "addr_region") => &["addr_region"],
        (_, "addr_postal") => &["addr_postal"],
        _ => &[],
    }
}

fn stg_arm(
    source: &str,
    spec: &SourceSpec,
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    rendering: Rendering,
) -> String {
    let std_version = single_quote(&config.versions.std_version);
    let region = &config.standardization.phone_default_region;
    let strip_plus = config.standardization.email_strip_plus_addressing;
    let placeholders: Vec<&str> = config
        .standardization
        .email_placeholders
        .iter()
        .map(String::as_str)
        .collect();
    let excluded = metadata_excluded(spec);
    let excluded_refs: Vec<&str> = excluded.iter().map(String::as_str).collect();
    let mut inline = Inline;
    let mut staged = Staged::default();
    let share: &mut dyn Share = match rendering {
        Rendering::Inline => &mut inline,
        Rendering::Staged => &mut staged,
    };
    // One place that both extracts a mapped column and applies its cleanse
    // rules, so no attribute can silently skip the transforms.
    let mut raw = |attribute: &str| {
        share.share(transformed(
            config,
            attribute,
            field(&spec.columns[attribute]),
        ))
    };
    let given_name = raw("given_name");
    let family_name = raw("family_name");
    let email = raw("email");
    let phone = raw("phone");
    let address_line = raw("address_line");
    let addr_city = raw("addr_city");
    let addr_region = raw("addr_region");
    let addr_postal = raw("addr_postal");
    let birth_date = raw("birth_date");

    let projection = format!(
        "source_system,\n    source_record_id,\n    content_hash,\n    '{std_version}' as std_version,\n    \
         {} as given_name,\n    {} as family_name,\n    {} as name_variants,\n    {},\n    {},\n    {},\n    \
         {} as birth_date,\n    {} as metadata,\n    try_cast({} as timestamp) as updated_at_source,\n    \
         ingest_batch_id,\n    ingested_at",
        name_norm_in(share, &given_name),
        name_norm_in(share, &family_name),
        // `name_variants` reads the given name too, so it sees the SAME cleansed
        // value the normalizer does — otherwise a nickname expansion could come
        // from the raw spelling and the two would disagree about one record.
        name_variants_in(share, &given_name, lexicon),
        email_norm_in(share, &email, strip_plus, &placeholders),
        phone_e164_in(share, &phone, region),
        address_parse_in(share, &address_line, &addr_city, &addr_region, &addr_postal),
        parse_date_in(share, &birth_date, &spec.date_format),
        source_metadata("payload", &excluded_refs),
        field(&spec.updated_at_column),
    );
    arm_select(
        &projection,
        raw_table,
        source,
        (rendering == Rendering::Staged).then_some(&staged),
    )
}

/// The `stg_records` SQL: one union arm per source, in sorted source order.
#[must_use]
pub fn stg_records_sql(config: &Config, raw_table: &str, lexicon: &str) -> String {
    stg_records_sql_rendered(config, raw_table, lexicon, Rendering::Inline)
}

fn stg_records_sql_rendered(
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    rendering: Rendering,
) -> String {
    let mut sources: Vec<&String> = config.sources.keys().collect();
    sources.sort();
    sources
        .iter()
        .map(|source| {
            stg_arm(
                source,
                &config.sources[*source],
                config,
                raw_table,
                lexicon,
                rendering,
            )
        })
        .collect::<Vec<_>>()
        .join("\nunion all\n")
}

/// The `int_std_records` SQL over a `stg_records` subquery: supersession (one
/// current row per key) + tombstone exclusion + the computed `record_key`,
/// under the identity conventions: a content-derived `id` leads
/// (`sha256('int_std_records:' || record_key)`) and the run-logical
/// `created_at`/`updated_at` stamps close the projection (a CTAS mart is
/// rebuilt whole, so both carry the building run's clock).
#[must_use]
pub fn int_std_records_sql(
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    run_at: &str,
) -> String {
    int_std_records_sql_rendered(config, raw_table, lexicon, run_at, Rendering::Inline)
}

/// [`int_std_records_sql`] with each source's repeated values computed once
/// (`Rendering::Staged`): the same rows, for a caller that standardizes one
/// record per statement, where planning the inlined copies dominates (#1429).
#[must_use]
pub fn int_std_records_sql_staged(
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    run_at: &str,
) -> String {
    int_std_records_sql_rendered(config, raw_table, lexicon, run_at, Rendering::Staged)
}

fn int_std_records_sql_rendered(
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    run_at: &str,
    rendering: Rendering,
) -> String {
    let payload = STD_PAYLOAD.join(", ");
    let stg = stg_records_sql_rendered(config, raw_table, lexicon, rendering);
    let run_at = single_quote(run_at);
    let record_key = checked_record_key_sql();
    format!(
        "with versions as (\n{stg}\n),\n\
         current_version as (\n  select {payload} from versions\n  \
         qualify row_number() over (partition by source_system, source_record_id \
         order by ingested_at desc, ingest_batch_id desc) = 1\n)\n\
         select sha256('int_std_records:' || source_system || ':' || source_record_id) as id,\n  \
         {record_key} as record_key, {payload},\n  \
         cast('{run_at}' as timestamp) as created_at,\n  \
         cast('{run_at}' as timestamp) as updated_at\n\
         from current_version\nwhere content_hash <> '{TOMBSTONE_CONTENT_HASH}'"
    )
}

/// Materialise `int_std_records` into `out_table` from the landed `raw_table`,
/// using the seeded `lexicon` relation for `name_variants`.
pub fn build_int_std_records(
    session: &Session,
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    out_table: &str,
    run_at: &str,
) -> anyhow::Result<()> {
    build_int_std_records_with(
        session,
        config,
        raw_table,
        lexicon,
        out_table,
        run_at,
        std_rows_per_bucket(),
    )
}

/// [`build_int_std_records`] with an explicit bucket size, so a test can force
/// many buckets on a small corpus without touching the process environment.
pub fn build_int_std_records_with(
    session: &Session,
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    out_table: &str,
    run_at: &str,
    rows_per_bucket: i64,
) -> anyhow::Result<()> {
    build_bucketed(session, raw_table, out_table, rows_per_bucket, |raw| {
        int_std_records_sql(config, raw, lexicon, run_at)
    })
}

/// [`build_int_std_records`] rendered with [`int_std_records_sql_staged`]: the
/// same table, for resolve's one-record probe (#1429).
pub fn build_int_std_records_staged(
    session: &Session,
    config: &Config,
    raw_table: &str,
    lexicon: &str,
    out_table: &str,
    run_at: &str,
) -> anyhow::Result<()> {
    build_bucketed(
        session,
        raw_table,
        out_table,
        std_rows_per_bucket(),
        |raw| int_std_records_sql_staged(config, raw, lexicon, run_at),
    )
}

/// Rows of `raw_table` standardized per statement (#558).
///
/// Standardization is one large projection plus a current-version window, and
/// DuckDB doesn't spill enough of it. A realistic 10M corpus ran class L out of
/// memory at 8GB, and again at 18GB (16.7/16.7 GiB). Locally, 2M rows needed
/// more than 1.5GB. So the corpus is standardized in hash buckets of its key.
/// The window partitions by `(source_system, source_record_id)`, and every
/// version of a key lands in the same bucket, so the union of the buckets is
/// exactly the single statement's result. `ER_STD_ROWS_PER_BUCKET` overrides it.
pub const DEFAULT_STD_ROWS_PER_BUCKET: i64 = 1_000_000;

fn std_rows_per_bucket() -> i64 {
    std::env::var("ER_STD_ROWS_PER_BUCKET")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|n: &i64| *n > 0)
        .unwrap_or(DEFAULT_STD_ROWS_PER_BUCKET)
}

/// Build `out_table` from `raw_table` in key-hash buckets. `sql_for` renders
/// the standardization over whatever relation it is handed. One bucket (any
/// corpus up to the bucket size) is the single statement this always was.
fn build_bucketed(
    session: &Session,
    raw_table: &str,
    out_table: &str,
    rows_per_bucket: i64,
    sql_for: impl Fn(&str) -> String,
) -> anyhow::Result<()> {
    let rows = session.count(raw_table).map_err(anyhow::Error::new)?;
    let per = rows_per_bucket.max(1);
    let buckets = ((rows + per - 1) / per).max(1);
    for bucket in 0..buckets {
        let source = if buckets == 1 {
            raw_table.to_string()
        } else {
            format!(
                "(select * from {raw_table} \
                 where hash(source_system, source_record_id) % {buckets} = {bucket})"
            )
        };
        let sql = sql_for(&source);
        let statement = if bucket == 0 {
            format!("create table {out_table} as\n{sql}")
        } else {
            format!("insert into {out_table}\n{sql}")
        };
        session
            .execute_batch(&statement)
            // `{e}` would print only DedupeError::Db's "database error" and drop
            // the duckdb::Error it carries as a source (that variant deliberately
            // does not interpolate it). Wrap instead of interpolate, so the chain
            // survives.
            .map_err(anyhow::Error::new)
            .with_context(|| format!("build {out_table} (bucket {bucket} of {buckets})"))?;
    }
    Ok(())
}

// ---- Account entity type (1.1b) --------------------------------------------
// A parallel standardization projection for `entity_type: account`. Additive:
// person functions above are untouched; `run_standardize` picks this path only
// when `config.entity_type == Account`. Mirrors the person shape (supersession +
// tombstone + computed record_key) over the Account attribute set, writing
// `acct_int_std_records` (er-schema `acct_std_payload`). No lexicon — company
// variants carry no synonym expansion.

/// The `acct_int_std_records` payload columns, in S5 order (mirror of
/// `er_schema::model::acct_std_payload`; `record_key` is computed + prepended).
pub const ACCT_STD_PAYLOAD: [&str; 19] = [
    "source_system",
    "source_record_id",
    "content_hash",
    "std_version",
    "company_name",
    "company_name_norm",
    "company_variants",
    "domain",
    "domain_norm",
    "phone_e164",
    "phone_valid",
    "addr_street",
    "addr_city",
    "addr_region",
    "addr_postal",
    "metadata",
    "updated_at_source",
    "ingest_batch_id",
    "ingested_at",
];

/// `null_semantics(lowercase_trim(field))` — the directly-mapped Account address
/// columns (no `address_line` parse; the Account schema has no addr_number/unit).
fn addr_passthrough(share: &mut dyn Share, col: &str) -> String {
    null_semantics_in(share, &lowercase_trim(col))
}

/// One Account `stg_records` union arm: projects `raw_records` through the Account
/// S4.2 macros into the Account staging shape.
fn acct_stg_arm(
    source: &str,
    spec: &SourceSpec,
    config: &Config,
    raw_table: &str,
    rendering: Rendering,
) -> String {
    let std_version = single_quote(&config.versions.std_version);
    let region = &config.standardization.phone_default_region;
    let excluded = metadata_excluded(spec);
    let excluded_refs: Vec<&str> = excluded.iter().map(String::as_str).collect();
    let mut inline = Inline;
    let mut staged = Staged::default();
    let share: &mut dyn Share = match rendering {
        Rendering::Inline => &mut inline,
        Rendering::Staged => &mut staged,
    };
    // The same one-extraction-point rule as the person arm's `raw` closure:
    // every attribute passes through `transformed`, so an account config's
    // `transforms` block cannot be silently ignored — which it was here until
    // the ignore-words dictionary (#799) made that gap observable.
    let mut raw = |attribute: &str| {
        share.share(transformed(
            config,
            attribute,
            field(&spec.columns[attribute]),
        ))
    };
    let company = raw("company_name");
    let domain = raw("domain");
    let phone = raw("phone");
    let addr_street = raw("addr_street");
    let addr_city = raw("addr_city");
    let addr_region = raw("addr_region");
    let addr_postal = raw("addr_postal");
    let projection = format!(
        "source_system,\n    source_record_id,\n    content_hash,\n    '{std_version}' as std_version,\n    \
         {} as company_name,\n    {} as company_name_norm,\n    {} as company_variants,\n    \
         {} as domain,\n    {} as domain_norm,\n    {},\n    \
         {} as addr_street,\n    {} as addr_city,\n    {} as addr_region,\n    {} as addr_postal,\n    \
         {} as metadata,\n    try_cast({} as timestamp) as updated_at_source,\n    \
         ingest_batch_id,\n    ingested_at",
        company_name_in(share, &company),
        company_name_norm_in(share, &company),
        company_variants_in(share, &company),
        domain_in(share, &domain),
        domain_norm_in(share, &domain),
        phone_e164_in(share, &phone, region),
        addr_passthrough(share, &addr_street),
        addr_passthrough(share, &addr_city),
        addr_passthrough(share, &addr_region),
        addr_passthrough(share, &addr_postal),
        source_metadata("payload", &excluded_refs),
        field(&spec.updated_at_column),
    );
    arm_select(
        &projection,
        raw_table,
        source,
        (rendering == Rendering::Staged).then_some(&staged),
    )
}

/// The Account `stg_records` SQL: one union arm per source, sorted source order.
#[must_use]
pub fn acct_stg_records_sql(config: &Config, raw_table: &str) -> String {
    acct_stg_records_sql_rendered(config, raw_table, Rendering::Inline)
}

fn acct_stg_records_sql_rendered(config: &Config, raw_table: &str, rendering: Rendering) -> String {
    let mut sources: Vec<&String> = config.sources.keys().collect();
    sources.sort();
    sources
        .iter()
        .map(|source| {
            acct_stg_arm(
                source,
                &config.sources[*source],
                config,
                raw_table,
                rendering,
            )
        })
        .collect::<Vec<_>>()
        .join("\nunion all\n")
}

/// The `acct_int_std_records` SQL: supersession + tombstone + computed record_key
/// over the Account staging rows (mirror of [`int_std_records_sql`], identity
/// conventions included: content-derived `id` first, run-logical stamps last).
#[must_use]
pub fn acct_int_std_records_sql(config: &Config, raw_table: &str, run_at: &str) -> String {
    acct_int_std_records_sql_rendered(config, raw_table, run_at, Rendering::Inline)
}

/// [`acct_int_std_records_sql`] with each source's repeated values computed
/// once: the account twin of [`int_std_records_sql_staged`] (#1429).
#[must_use]
pub fn acct_int_std_records_sql_staged(config: &Config, raw_table: &str, run_at: &str) -> String {
    acct_int_std_records_sql_rendered(config, raw_table, run_at, Rendering::Staged)
}

fn acct_int_std_records_sql_rendered(
    config: &Config,
    raw_table: &str,
    run_at: &str,
    rendering: Rendering,
) -> String {
    let payload = ACCT_STD_PAYLOAD.join(", ");
    let stg = acct_stg_records_sql_rendered(config, raw_table, rendering);
    let run_at = single_quote(run_at);
    let record_key = checked_record_key_sql();
    format!(
        "with versions as (\n{stg}\n),\n\
         current_version as (\n  select {payload} from versions\n  \
         qualify row_number() over (partition by source_system, source_record_id \
         order by ingested_at desc, ingest_batch_id desc) = 1\n)\n\
         select sha256('acct_int_std_records:' || source_system || ':' || source_record_id) as id,\n  \
         {record_key} as record_key, {payload},\n  \
         cast('{run_at}' as timestamp) as created_at,\n  \
         cast('{run_at}' as timestamp) as updated_at\n\
         from current_version\nwhere content_hash <> '{TOMBSTONE_CONTENT_HASH}'"
    )
}

/// Materialise `acct_int_std_records` into `out_table` from the landed `raw_table`.
pub fn build_acct_int_std_records(
    session: &Session,
    config: &Config,
    raw_table: &str,
    out_table: &str,
    run_at: &str,
) -> anyhow::Result<()> {
    build_bucketed(
        session,
        raw_table,
        out_table,
        std_rows_per_bucket(),
        |raw| acct_int_std_records_sql(config, raw, run_at),
    )
}

/// [`build_acct_int_std_records`] rendered with
/// [`acct_int_std_records_sql_staged`]: the same table, for resolve's
/// one-record probe (#1429).
pub fn build_acct_int_std_records_staged(
    session: &Session,
    config: &Config,
    raw_table: &str,
    out_table: &str,
    run_at: &str,
) -> anyhow::Result<()> {
    build_bucketed(
        session,
        raw_table,
        out_table,
        std_rows_per_bucket(),
        |raw| acct_int_std_records_sql_staged(config, raw, run_at),
    )
}
