//! The S4.2 standardization macros as DuckDB SQL generators (port of the
//! retired dbt `macros/std/*.sql`).
//!
//! Each macro is pure Jinja over DuckDB string functions (no parsing library —
//! S2.1), so the Rust port is a function that renders the same SQL expression,
//! executed through dedupe-core's session. DuckDB runs identical SQL, so the
//! output is byte-identical to that pipeline's; the rendered text need not match
//! the macro's whitespace, only its semantics. Region and other `standardization`
//! settings are resolved at render time (the caller passes them), exactly as the
//! macros resolve them from the `standardization` var.
//!
//! Every generator that reads a value more than once routes it through a
//! [`Share`]. The plain functions use [`Inline`], which returns the value's own
//! text, so their output is exactly the text they always rendered; the `_in`
//! variants take any [`Share`], and [`Staged`] computes each such value once.

/// Where a generator puts a value it reads more than once (#1429).
///
/// The generators are text templates, so a value read twice is rendered, and
/// evaluated, twice, and the copies nest: `null_semantics` reads its input
/// twice, `name_variants` reads `name_norm` three times, and `phone_e164` reads
/// its input dozens of times. One person record's standardization rendered 83
/// copies of its 11 payload fields. DuckDB binds, plans and evaluates every
/// copy. Over a corpus that cost is per row; for resolve's one-record probe it
/// was most of the request.
pub trait Share {
    /// An expression that evaluates to `expr`: `expr` itself, or a reference
    /// to where it was computed.
    fn share(&mut self, expr: String) -> String;
}

/// Renders a shared value in place: the generators' original text.
#[derive(Debug, Default, Clone, Copy)]
pub struct Inline;

impl Share for Inline {
    fn share(&mut self, expr: String) -> String {
        expr
    }
}

/// Computes each shared value once, as a column of a projection below the one
/// that reads it, and returns that column's name.
///
/// A value's projection is one above the deepest shared value it reads, so
/// [`Staged::wrap`] nests one projection per level over the input relation.
/// Identical text is shared once. The answer is the inline rendering's: every
/// shared value is a deterministic expression that cannot fail (string, list,
/// regex and date functions over the record's own fields), so computing it
/// unconditionally rather than inside the CASE branch that reads it changes
/// nothing but how often it runs.
#[derive(Debug, Default, Clone)]
pub struct Staged {
    /// `(column, expression, level)`, in the order they were shared.
    values: Vec<(String, String, usize)>,
}

impl Share for Staged {
    fn share(&mut self, expr: String) -> String {
        if is_identifier(&expr) {
            return expr;
        }
        if let Some((column, ..)) = self.values.iter().find(|(_, e, _)| *e == expr) {
            return column.clone();
        }
        // A quoted name cannot be a prefix of another (the closing quote), so
        // `contains` finds exactly the shared values this one reads.
        let level = 1 + self
            .values
            .iter()
            .filter(|(column, ..)| expr.contains(column.as_str()))
            .map(|(.., level)| *level)
            .max()
            .unwrap_or(0);
        let column = format!("\"__std_{}\"", self.values.len());
        self.values.push((column.clone(), expr, level));
        column
    }
}

impl Staged {
    /// `relation` (a parenthesized subquery or a table name) with one
    /// projection per level above it, each adding that level's shared values
    /// to every column below. A generator's projection selects from this.
    #[must_use]
    pub fn wrap(&self, relation: &str) -> String {
        let depth = self
            .values
            .iter()
            .map(|(.., level)| *level)
            .max()
            .unwrap_or(0);
        let mut from = format!("{relation} as __std_level_0");
        for level in 1..=depth {
            let columns = self
                .values
                .iter()
                .filter(|(.., l)| *l == level)
                .map(|(column, expr, _)| format!("{expr} as {column}"))
                .collect::<Vec<_>>()
                .join(",\n    ");
            from = format!("(select *,\n    {columns}\nfrom {from}) as __std_level_{level}");
        }
        from
    }

    /// How many values are computed once rather than in place.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether nothing was shared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// A bare or double-quoted identifier (a column, or a literal keyword such as
/// `null`): already as cheap as a reference to it.
fn is_identifier(expr: &str) -> bool {
    let bare = expr
        .strip_prefix('"')
        .and_then(|e| e.strip_suffix('"'))
        .unwrap_or(expr);
    !bare.is_empty()
        && !bare.starts_with(|c: char| c.is_ascii_digit())
        && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// S4.2 `lowercase_trim(col)`: NFC-normalize, trim, lower, NFC again; `''` -> NULL.
/// The trailing NFC is load-bearing (lowering can compose a sequence the leading
/// NFC could not), and `nullif(…, '')` makes "absent" spell exactly one way.
#[must_use]
pub fn lowercase_trim(col: &str) -> String {
    format!("nullif(nfc_normalize(lower(trim(nfc_normalize({col})))), '')")
}

/// The S4.2 sentinel vocabulary, lowercase, as a SQL list body (`null_semantics`
/// compares the lowered/trimmed value against it).
pub const NULL_SENTINELS_SQL: &str = "'', 'null', 'n/a', '-', 'unknown'";

/// S4.2 `null_semantics(col)`: map the sentinel vocabulary to NULL, pass anything
/// else through VERBATIM (presence only; `lowercase_trim` decides spelling).
#[must_use]
pub fn null_semantics(col: &str) -> String {
    null_semantics_in(&mut Inline, col)
}

/// [`null_semantics`], reading `col` through `share`.
#[must_use]
pub fn null_semantics_in(share: &mut dyn Share, col: &str) -> String {
    let col = share.share(col.to_string());
    format!(
        "case when list_contains([{NULL_SENTINELS_SQL}], lower(trim({col}))) then null else {col} end"
    )
}

/// S4.2 `phone_e164(col)`: the two projections S5 names on `int_std_records`,
/// `phone_e164` and `phone_valid`. `region` is the `standardization.
/// phone_default_region` value (ISO alpha-2), resolved here and uppercased; v1
/// renders the NANP only (`US`), yielding NULL for any other region rather than a
/// guessed rendering. A value already carrying `+` is treated as E.164 and never
/// re-prefixed.
#[must_use]
pub fn phone_e164(col: &str, region: &str) -> String {
    phone_e164_in(&mut Inline, col, region)
}

/// [`phone_e164`], with its repeated values read through `share`.
#[must_use]
pub fn phone_e164_in(share: &mut dyn Share, col: &str, region: &str) -> String {
    let region = region.to_uppercase();
    let present = null_semantics_in(share, &lowercase_trim(col));
    let present = share.share(present);
    let digits = share.share(format!("regexp_replace({present}, '[^0-9]', '', 'g')"));
    let is_e164 = format!("starts_with({present}, '+')");
    let e164_ok = format!("length({digits}) between 7 and 15 and not starts_with({digits}, '0')");
    let region_branches = if region == "US" {
        format!(
            " when length({digits}) = 10 then '+1' || {digits} \
             when length({digits}) = 11 and starts_with({digits}, '1') then '+' || {digits}"
        )
    } else {
        String::new()
    };
    let rendered = share.share(format!(
        "case when {is_e164} then case when {e164_ok} then '+' || {digits} end{region_branches} end"
    ));
    format!(
        "{rendered} as phone_e164, \
         case when {present} is null then null else {rendered} is not null end as phone_valid"
    )
}

/// S4.2 `email_norm(col)`: the two projections `email` and `email_valid`.
/// `strip_plus_addressing` and `placeholders` come from the `standardization` var
/// (S6). A configured placeholder nulls to `email=NULL, email_valid=NULL` (no
/// evidence), distinct from an unparsable value (`email=NULL, email_valid=false`).
/// The validity pattern is the S6.1 V16 placeholder pattern in RE2.
#[must_use]
pub fn email_norm(col: &str, strip_plus_addressing: bool, placeholders: &[&str]) -> String {
    email_norm_in(&mut Inline, col, strip_plus_addressing, placeholders)
}

/// [`email_norm`], with its repeated values read through `share`.
#[must_use]
pub fn email_norm_in(
    share: &mut dyn Share,
    col: &str,
    strip_plus_addressing: bool,
    placeholders: &[&str],
) -> String {
    let mut normalized = lowercase_trim(col);
    if strip_plus_addressing {
        // Only the first `+...` run of the local part, and only before the `@`.
        normalized = format!("regexp_replace({normalized}, '[+][^@]*@', '@')");
    }
    let normalized = share.share(normalized);
    let valid = share.share(format!(
        "regexp_full_match({normalized}, '[^@[:space:]]+@[^@[:space:]]+[.][^@[:space:]]+')"
    ));
    let is_placeholder = if placeholders.is_empty() {
        "false".to_string()
    } else {
        let literals = placeholders
            .iter()
            .map(|p| p.replace('\'', "''"))
            .collect::<Vec<_>>()
            .join("', '");
        share.share(format!("{normalized} in ('{literals}')"))
    };
    format!(
        "case when {is_placeholder} or not {valid} then null else {normalized} end as email, \
         case when {normalized} is null or {is_placeholder} then null else {valid} end as email_valid"
    )
}

/// S4.2 `name_norm(col)`: a scalar expression applied to `given_name` /
/// `family_name`. `lowercase_trim`, then diacritic fold (re-composed to NFC),
/// then `-`/`_` → space, then strip `. ' ’ ,`, then collapse internal whitespace,
/// then `null_semantics` LAST (so the macro is unconditionally idempotent).
#[must_use]
pub fn name_norm(col: &str) -> String {
    name_norm_in(&mut Inline, col)
}

/// [`name_norm`], with its repeated values read through `share`.
#[must_use]
pub fn name_norm_in(share: &mut dyn Share, col: &str) -> String {
    let lowered = lowercase_trim(col);
    let folded = format!("nfc_normalize(strip_accents({lowered}))");
    let separators = format!("regexp_replace({folded}, '[-_]', ' ', 'g')");
    // `''` is one apostrophe to DuckDB; the class is `.` `'` `’` `,`.
    let punctuated = format!("regexp_replace({separators}, '[.''’,]', '', 'g')");
    let collapsed = format!("trim(regexp_replace({punctuated}, '[[:space:]]+', ' ', 'g'))");
    null_semantics_in(share, &format!("nullif({collapsed}, '')"))
}

/// The precision a `strptime` format can resolve to (S4.2): `day` if it carries a
/// day token (`%d`/`%-d`/`%j`), else `month` if a month token (`%m`/`%-m`/`%b`/`%B`),
/// else `year`. `%%` (a literal percent) is stripped first so it cannot be read as
/// a token prefix.
#[must_use]
pub fn date_precision(fmt: &str) -> &'static str {
    let format = fmt.replace("%%", "");
    const DAY: [&str; 3] = ["%d", "%-d", "%j"];
    const MONTH: [&str; 4] = ["%m", "%-m", "%b", "%B"];
    if DAY.iter().any(|t| format.contains(t)) {
        "day"
    } else if MONTH.iter().any(|t| format.contains(t)) {
        "month"
    } else {
        "year"
    }
}

/// S4.2 `parse_date(col, fmt)`: the scalar `birth_date DATE`. `fmt` is the
/// source's `sources.<name>.date_format` (S6), resolved at render time. A format
/// that cannot express a day renders a typed NULL (no `try_strptime` at all, so a
/// `%Y` source cannot fabricate January 1st); otherwise `try_strptime` refuses a
/// value the format does not fully describe. `null_semantics` runs first so a
/// sentinel is absence, not a parse failure.
#[must_use]
pub fn parse_date(col: &str, fmt: &str) -> String {
    parse_date_in(&mut Inline, col, fmt)
}

/// [`parse_date`], with its repeated values read through `share`.
#[must_use]
pub fn parse_date_in(share: &mut dyn Share, col: &str, fmt: &str) -> String {
    if date_precision(fmt) != "day" {
        return "cast(null as date)".to_string();
    }
    let present = null_semantics_in(share, &lowercase_trim(col));
    let escaped = fmt.replace('\'', "''");
    format!("cast(try_strptime({present}, '{escaped}') as date)")
}

/// S4.2 `source_metadata(payload, spec)`: preserve the unmapped source fields of
/// `payload` (a JSON column) verbatim as a JSON object, keys sorted for
/// deterministic repeated deliveries. `excluded` is the set of keys NOT kept — the
/// caller builds it as `[record_id_column, updated_at_column, "persona_id"]` plus
/// every mapped `columns[attr]`. JSON pointers keep punctuation in field names
/// literal (`~`->`~0`, `/`->`~1`).
#[must_use]
pub fn source_metadata(payload: &str, excluded: &[&str]) -> String {
    let literals = excluded
        .iter()
        .map(|e| e.replace('\'', "''"))
        .collect::<Vec<_>>()
        .join("', '");
    format!(
        // `lambda k:`, not the older `k ->`. DuckDB 2.0 turned the single-arrow
        // lambda form into a binder ERROR ("Deprecated lambda arrow (->)
        // detected"), recoverable only by setting
        // `lambda_syntax='ENABLE_SINGLE_ARROW'`, which the same release says is
        // going away next. These two lambdas are the only ones in the governed
        // generator surface, and `er_sql_check::rewrite` strips them by regex
        // before planning — so that pair of patterns must change with this one.
        "to_json(map_from_entries(list_transform(\
         list_sort(list_filter(coalesce(json_keys({payload}), []::varchar[]), \
         lambda k: not list_contains(['{literals}'], k))), \
         lambda k: struct_pack(key := k, value := json_extract({payload}, \
         '/' || replace(replace(k, '~', '~0'), '/', '~1'))))))"
    )
}

/// S4.2 `address_parse(address_line, city, region, postal)`: the six `addr_*`
/// projections. Only `addr_number`/`addr_street`/`addr_unit` are parsed from
/// `address_line` (the SQL twin of [`crate::address::RegexV1Parser`], sharing its
/// three pattern constants verbatim — that shared definition is the cross-check);
/// `addr_city`/`addr_region`/`addr_postal` are `null_semantics(lowercase_trim(...))`
/// pass-throughs that map directly from their own columns (S6). All three parsed
/// components are NULL unless the street is. Pass-through cols default to the SQL
/// literal `null` so a one-input harness can render over an address line alone.
#[must_use]
pub fn address_parse(address_line: &str, city: &str, region: &str, postal: &str) -> String {
    address_parse_in(&mut Inline, address_line, city, region, postal)
}

/// [`address_parse`], with its repeated values read through `share`.
#[must_use]
pub fn address_parse_in(
    share: &mut dyn Share,
    address_line: &str,
    city: &str,
    region: &str,
    postal: &str,
) -> String {
    use crate::address::{ADDRESS_NUMBER_PATTERN, ADDRESS_PO_BOX_PATTERN, ADDRESS_UNIT_PATTERN};
    let stripped = format!(
        "regexp_replace({}, '[.,]', '', 'g')",
        lowercase_trim(address_line)
    );
    let collapsed =
        format!("nullif(trim(regexp_replace({stripped}, '[[:space:]]+', ' ', 'g')), '')");
    let vocabulary = null_semantics_in(share, &collapsed);
    let vocabulary = share.share(vocabulary);
    let line = share.share(format!(
        "case when regexp_full_match({vocabulary}, '{ADDRESS_PO_BOX_PATTERN}') then null else {vocabulary} end"
    ));
    let unit = format!("nullif(regexp_extract({line}, '{ADDRESS_UNIT_PATTERN}', 2), '')");
    let rest = share.share(format!(
        "trim(regexp_replace({line}, '{ADDRESS_UNIT_PATTERN}', ''))"
    ));
    let number = format!("nullif(regexp_extract({rest}, '{ADDRESS_NUMBER_PATTERN}', 1), '')");
    let street = share.share(format!(
        "nullif(trim(regexp_replace({rest}, '{ADDRESS_NUMBER_PATTERN}', '')), '')"
    ));
    let city = null_semantics_in(share, &lowercase_trim(city));
    let region = null_semantics_in(share, &lowercase_trim(region));
    let postal = null_semantics_in(share, &lowercase_trim(postal));
    format!(
        "case when {street} is null then null else {number} end as addr_number, \
         {street} as addr_street, \
         case when {street} is null then null else {unit} end as addr_unit, \
         {city} as addr_city, {region} as addr_region, {postal} as addr_postal"
    )
}

/// S4.2 `name_variants(col)`: the `LIST(VARCHAR) NOT NULL` column. Never SQL NULL
/// — the EMPTY list when `name_norm(col)` is NULL, else a list whose element 0 is
/// exactly `name_norm(col)` (the symmetry guarantee, built by PREPENDING rather
/// than union+sort) followed by the sorted, de-duplicated one-hop lexicon
/// neighbours (symmetric read of the `active` rows; never a transitive closure).
/// `lexicon` is the qualified `nickname_variants` relation name.
#[must_use]
pub fn name_variants(col: &str, lexicon: &str) -> String {
    name_variants_in(&mut Inline, col, lexicon)
}

/// [`name_variants`], with its repeated values read through `share`.
#[must_use]
pub fn name_variants_in(share: &mut dyn Share, col: &str, lexicon: &str) -> String {
    let normalized = name_norm_in(share, col);
    let normalized = share.share(normalized);
    format!(
        "case when {normalized} is null then cast([] as varchar[]) \
         else list_prepend({normalized}, coalesce(( \
         select list_sort(list_distinct(list(edge.variant_other))) \
         from (select variant_a as variant_self, variant_b as variant_other from {lexicon} where active \
         union all \
         select variant_b as variant_self, variant_a as variant_other from {lexicon} where active) as edge \
         where edge.variant_self = {normalized}), cast([] as varchar[]))) end"
    )
}

/// Account `company_name` (light): lowercase/trim + sentinel NULLing, value kept
/// VERBATIM otherwise (the display-ish form; `company_name_norm` is the
/// match key).
#[must_use]
pub fn company_name(col: &str) -> String {
    company_name_in(&mut Inline, col)
}

/// [`company_name`], with its repeated values read through `share`.
#[must_use]
pub fn company_name_in(share: &mut dyn Share, col: &str) -> String {
    null_semantics_in(share, &lowercase_trim(col))
}

/// Account `company_name_norm` (aggressive match key): lowercase/trim, diacritic
/// fold, drop `. , ' ’ &`, map `- / _` to space, collapse whitespace, then strip
/// ONE trailing legal-suffix token (inc/llc/corp/ltd/co/…). `null_semantics` LAST
/// so the macro is idempotent. NULL in → NULL out.
#[must_use]
pub fn company_name_norm(col: &str) -> String {
    company_name_norm_in(&mut Inline, col)
}

/// [`company_name_norm`], with its repeated values read through `share`.
#[must_use]
pub fn company_name_norm_in(share: &mut dyn Share, col: &str) -> String {
    let lowered = lowercase_trim(col);
    let folded = format!("nfc_normalize(strip_accents({lowered}))");
    let depunct = format!("regexp_replace({folded}, '[.,''’&]', '', 'g')");
    let spaced = format!("regexp_replace({depunct}, '[-/_]', ' ', 'g')");
    let collapsed = format!("trim(regexp_replace({spaced}, '[[:space:]]+', ' ', 'g'))");
    let suffix = "(inc|incorporated|llc|corp|corporation|ltd|limited|co|company|gmbh|plc|llp|lp)";
    let desuffixed = format!("trim(regexp_replace({collapsed}, '[[:space:]]{suffix}$', ''))");
    null_semantics_in(share, &format!("nullif({desuffixed}, '')"))
}

/// Account `company_variants`: the `LIST(VARCHAR) NOT NULL` column. Never SQL NULL
/// — the EMPTY list when [`company_name_norm`] is NULL, else a one-element list of
/// the norm (no lexicon; the Account analogue of `name_variants`' non-null
/// contract, without synonym expansion).
#[must_use]
pub fn company_variants(col: &str) -> String {
    company_variants_in(&mut Inline, col)
}

/// [`company_variants`], with its repeated values read through `share`.
#[must_use]
pub fn company_variants_in(share: &mut dyn Share, col: &str) -> String {
    let normalized = company_name_norm_in(share, col);
    let normalized = share.share(normalized);
    format!(
        "case when {normalized} is null then cast([] as varchar[]) else list_value({normalized}) end"
    )
}

/// Account `domain` (light): lowercase/trim + sentinel NULLing, verbatim otherwise.
#[must_use]
pub fn domain(col: &str) -> String {
    domain_in(&mut Inline, col)
}

/// [`domain`], with its repeated values read through `share`.
#[must_use]
pub fn domain_in(share: &mut dyn Share, col: &str) -> String {
    null_semantics_in(share, &lowercase_trim(col))
}

/// Account `domain_norm`: lowercase/trim, strip `https?://` scheme, a leading
/// `www.`, any path/query (from the first `/` or `?`), and a trailing dot.
/// `null_semantics` LAST. NULL in → NULL out.
#[must_use]
pub fn domain_norm(col: &str) -> String {
    domain_norm_in(&mut Inline, col)
}

/// [`domain_norm`], with its repeated values read through `share`.
#[must_use]
pub fn domain_norm_in(share: &mut dyn Share, col: &str) -> String {
    let lowered = lowercase_trim(col);
    let noscheme = format!("regexp_replace({lowered}, '^https?://', '')");
    let nowww = format!("regexp_replace({noscheme}, '^www[.]', '')");
    let nopath = format!("regexp_replace({nowww}, '[/?].*$', '')");
    let notrail = format!("regexp_replace({nopath}, '[.]+$', '')");
    null_semantics_in(share, &format!("nullif({notrail}, '')"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_precision_tokens() {
        assert_eq!(date_precision("%Y-%m-%d"), "day");
        assert_eq!(date_precision("%m/%d/%Y"), "day");
        assert_eq!(date_precision("%Y-%m"), "month");
        assert_eq!(date_precision("%Y"), "year");
        assert_eq!(parse_date("col", "%Y"), "cast(null as date)");
    }

    #[test]
    fn region_is_uppercased_and_us_adds_nanp_branches() {
        let us = phone_e164("col", "us");
        assert!(us.contains("'+1' ||"), "US renders the NANP +1 branch");
        let gb = phone_e164("col", "GB");
        assert!(!gb.contains("'+1' ||"), "non-US renders no +1 branch");
    }

    #[test]
    fn helpers_render_expected_shape() {
        assert_eq!(
            lowercase_trim("x"),
            "nullif(nfc_normalize(lower(trim(nfc_normalize(x)))), '')"
        );
        assert!(null_semantics("x").contains("list_contains(['', 'null', 'n/a', '-', 'unknown']"));
    }
}
