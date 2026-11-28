//! Compile a tenant's declared `comparisons:` / `blocking:` into the settings
//! document the engine loads.
//!
//! # Why this exists
//!
//! The config DSL was already there. A tenant config declares, and has always
//! declared, exactly this:
//!
//! ```yaml
//! comparisons:
//!   given_name: { levels: [exact, "jaro_winkler:0.90", variant_match], tf: true }
//!   email:      { levels: [exact, username_exact], tf: true }
//! blocking:
//!   - { key_type: email_exact, expr: email }
//! ```
//!
//! It is validated at publish, canonicalized into `config_hash`, rendered in
//! the config studio — and **never read by anything that runs**. The level
//! tokens were free strings with no interpreter: the SQL the engine actually
//! executed came from a model JSON file named by `ER_MODEL_PATH`, authored by
//! hand out of band. So every "configurable matching" capability was
//! configurable only by editing a file on a disk the tenant cannot reach.
//!
//! This module is that missing interpreter. It is deliberately *not* a new
//! language: the token set below is read off the committed `model_test_v1.json`,
//! so compiling the committed `test.yaml` reproduces that model's structure
//! level-for-level (`tests/compile.rs` asserts it). What the compiler adds on
//! top is the parts of the DSL that had nowhere to live — per-field weights, an
//! explicit null policy, and derived keys.
//!
//! # Classic models are Fellegi-Sunter models
//!
//! A competitor would ship two engines here: a "classic" weighted-sum matcher
//! and a trained probabilistic one. We ship one. A classic model is a
//! Fellegi-Sunter model whose parameters were *declared* rather than learned:
//! [`weights_to_probabilities`] turns each field's weight into the m/u pair that
//! makes that field contribute the intended share of the score. The consequence
//! worth having is that a hand-weighted model still produces the same evidence
//! waterfall, the same per-pair explanation and the same threshold semantics as
//! a trained one — there is no second code path to keep honest.
//!
//! A compiled model is a starting point, not a trained one: [`compile`] records
//! that in the model's own provenance, and training (when it lands) replaces the
//! declared parameters with estimated ones under a new version.

use std::collections::BTreeMap;

use dedupe_core::settings::json::{
    BlockingRuleJson, ComparisonJson, ComparisonLevelJson, HierarchyJson, LinkType, SettingsJson,
};
use er_config::{
    ComparisonGroupSpec, ComparisonSpec, Config, EntityType, MatchConstraints, NullPolicy,
};

/// Why a config could not be compiled. No `#[from]` sources to interpolate —
/// every variant is self-describing, because the message is shown to whoever
/// wrote the config.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CompileError {
    #[error("comparisons.{column} declares no levels; a comparison needs at least one")]
    NoLevels { column: String },
    #[error(
        "constraints.exclude_hierarchy.parent {key:?} is not a source column name: it is \
         spliced into the closure's JSON lookup, so only letters, digits and underscores are \
         accepted"
    )]
    BadHierarchyParent { key: String },
    #[error(
        "comparisons.{column} declares level {level:?}, which is not a comparator this engine \
         knows. Known: exact, jaro_winkler:<0..1>, levenshtein:<n>, variant_match, \
         username_exact, domain_exact, first_n:<n>, dob_same_year_month, \
         date_within_days:<n>, date_transposed, numeric_within:<tol>, \
         numeric_within_pct:<pct>, address_components, contains, \
         datetime_within_hours:<n>, geo_within_km:<km>"
    )]
    UnknownLevel { column: String, level: String },
    #[error("comparisons.{column} level {level:?} has a bad parameter: {reason}")]
    BadLevelParameter {
        column: String,
        level: String,
        reason: String,
    },
    #[error(
        "the declared comparison weights total {total}, not 100. Either make them total 100 or \
         leave every weight unset and they will be shared equally"
    )]
    WeightsNotHundred { total: String },
    #[error("comparison or group `{column}` has weight {weight}, which is not in 0..=100")]
    WeightOutOfRange { column: String, weight: String },
    #[error("comparison_groups.{group} declares no levels; a comparison needs at least one")]
    GroupNoLevels { group: String },
    #[error(
        "comparison_groups.{group} names {count} attribute(s); a group needs at least two — \
         a one-attribute group is a comparison"
    )]
    GroupTooSmall { group: String, count: usize },
    #[error(
        "comparison_groups.{group} sets tf: true, but a pooled comparison has no single \
         term-frequency distribution: each member attribute has its own, and attaching one \
         would mis-weight the others. Drop tf, or compare the attributes individually"
    )]
    GroupTfUnsupported { group: String },
    #[error(
        "comparison_groups.{group} declares level {level:?}, which is bound to fixed columns \
         (the entity type's variants column, or the schema's addr_*) and has no cross-field \
         reading. Group-capable tokens: exact, jaro_winkler:<0..1>, levenshtein:<n>, \
         username_exact, domain_exact, first_n:<n>, dob_same_year_month, date_within_days:<n>, \
         date_transposed, numeric_within:<tol>, numeric_within_pct:<pct>, contains, \
         datetime_within_hours:<n>, geo_within_km:<km>"
    )]
    LevelNotGroupCapable { group: String, level: String },
    #[error(
        "comparison_groups.{name} collides with comparisons.{name}: both compile to a \
         comparison named `{name}`, and the model would carry two gamma columns for it. \
         Rename one of them"
    )]
    GroupNameCollision { name: String },
    /// A declared score scale that would produce a model nobody wants.
    ///
    /// Refused rather than clamped, because both failure modes are silent in
    /// the output: at zero bits no pair ever accumulates enough evidence to
    /// merge and the run reports "no duplicates", and at a negative value
    /// agreement becomes evidence AGAINST a match, so the model works
    /// backwards while still producing scores that look like scores.
    #[error("thresholds.{field} is {value}, which is not in {range}. {reason}")]
    ScaleOutOfRange {
        field: &'static str,
        value: String,
        range: &'static str,
        reason: &'static str,
    },
}

/// How much evidence a field at full agreement contributes, in bits of log2
/// Bayes factor, when it carries 100% of the weight.
///
/// Calibrated, not guessed. Summing the committed trained model's own exact-level
/// Bayes factors across its six comparisons comes to roughly 60 bits, so that is
/// how loud a model over this corpus has to be — and a grid search over
/// base_10 confirms it: at 20 bits the compiled model finds 18 clusters where
/// there are 10 (it never accumulates enough evidence for the pairs that
/// disagree on a field or two), and at 120 bits it finds 9 — it has started
/// *merging distinct people*. 55–60 bits reproduces the committed membership
/// exactly across every disagreement ratio tried, so 60 sits inside the stable
/// region rather than on its edge.
///
/// The lesson worth keeping: louder is not safer. Over-weighting trades missed
/// duplicates for false merges, which is the more expensive mistake.
///
/// That grid search is no longer only a story: `lake_e2e`'s
/// `the_score_scale_constant_sits_inside_its_calibrated_region` re-runs it on
/// every DuckLake tier and reproduces the numbers above exactly — 10 entities at
/// 60 bits, 18 at 20, 9 at 120. It was prose-only until then, so the number
/// every compiled model depends on was protected by nothing, and turning it up
/// "to be safe" would have passed every gate while merging distinct people.
/// The comparator algorithm version compiled models are stamped with.
///
/// A level token names an algorithm and a threshold (`jaro_winkler:0.90`),
/// not the implementation behind it — and the implementation is what a pair
/// actually scores against. Bump this when any comparator's SQL semantics
/// change (a fix or improvement to what a token compiles to), never for a
/// refactor that leaves the emitted SQL byte-identical. Models stamped with
/// an older version keep it: their scores are computed by the SQL frozen in
/// their own document, so a bump re-groups nothing until the model is
/// recompiled.
pub const COMPARATOR_ALGORITHM_VERSION: u32 = 1;

/// How many parent hops a hierarchy exclusion walks — deep enough for any real
/// org tree, and the cycle guard for a corrupted one. Stamped into the model
/// (`settings.hierarchy.max_depth`) so a compiled model's behaviour does not
/// move when this default does.
const HIERARCHY_MAX_DEPTH: u32 = 10;

const DEFAULT_FULL_AGREEMENT_BITS: f64 = 60.0;

/// The account scale (#663), used when an `entity_type: account` config
/// declares none. Two account corpora with declared truth bound it: `acct_10`
/// resolves exactly only from 44 bits up (below, the Initech d/b/a pair on a
/// transposed domain is missed), and `acct_16` keeps the shared-switchboard
/// pair apart only up to 48 (above, two distinct companies fuse) — both with a
/// near-match level on `domain_norm` and `auto_merge: 0.99`, which the
/// recommended account config carries. 60, the person scale, over-merges
/// accounts on both corpora. The window is narrow and two corpora are thin
/// evidence, so a tenant with its own measurement (`er train`) should declare
/// `thresholds.full_agreement_bits`.
pub const ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS: f64 = 44.0;

/// What disagreement costs, as a fraction of what agreement earns.
///
/// Well below 1.0, because a mismatched field is weaker evidence against a pair
/// than a matching field is for it: people change surnames, mistype emails and
/// move house, while coincidental exact agreement on a strong field is rare.
/// The committed trained model shows the same asymmetry — its exact-email level
/// is worth about +12.7 bits while its "all other comparisons" level costs only
/// about -2.5.
///
/// 0.2 is interior to the calibrated region: at 60 bits the committed membership
/// reproduces across 0.05–0.30, and the ratio only starts to matter once the
/// scale is pushed past 60.
const DEFAULT_DISAGREEMENT_RATIO: f64 = 0.2;

/// The scale of the weight→evidence mapping.
///
/// Weights say how fields rank *against each other*; these two say how loud the
/// whole model is. They are options rather than constants because the right
/// scale depends on how dirty the corpus is — on a corpus where duplicates
/// differ in several fields, agreement has to be worth more than disagreement
/// costs, or no cluster ever forms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompileOptions {
    /// Bits of log2 Bayes factor a field at full agreement contributes when it
    /// carries 100% of the weight.
    pub full_agreement_bits: f64,
    /// What disagreement costs, as a fraction of what agreement earns.
    pub disagreement_ratio: f64,
}

impl Default for CompileOptions {
    fn default() -> Self {
        CompileOptions {
            full_agreement_bits: DEFAULT_FULL_AGREEMENT_BITS,
            disagreement_ratio: DEFAULT_DISAGREEMENT_RATIO,
        }
    }
}

impl CompileOptions {
    /// The scale this config asks for, falling back to the global defaults for
    /// whichever half it does not set.
    ///
    /// This is what closes a loop that was open: the defaults were calibrated on
    /// the person reference model, `compile_with` existed so a different scale
    /// could be supplied, and **nothing in production ever called it** — so the
    /// numbers were global in practice however corpus-dependent their own doc
    /// comments said they were. `er train` reports what a corpus supports; now a
    /// config can say so.
    ///
    /// Defaulting per-field rather than all-or-nothing on purpose: the two knobs
    /// answer different questions (how loud, and how much a mismatch costs), and
    /// a tenant acting on a measured bits figure should not have to restate the
    /// disagreement ratio to do it.
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        let defaults = Self::default();
        // Accounts and persons are scored on different scales (#663): the
        // person default over-merges accounts.
        let default_bits = match config.entity_type {
            er_config::EntityType::Account => ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS,
            er_config::EntityType::Person => defaults.full_agreement_bits,
        };
        CompileOptions {
            full_agreement_bits: config
                .thresholds
                .full_agreement_bits
                .unwrap_or(default_bits),
            disagreement_ratio: config
                .thresholds
                .disagreement_ratio
                .unwrap_or(defaults.disagreement_ratio),
        }
    }
}

/// The anchored side of each m/u pair: how often the *likely* outcome happens.
///
/// 0.9, not 1.0, because neither side of a comparison is ever certain — a true
/// match usually agrees on a weighted field, and a non-match usually does not.
const BASE_P: f64 = 0.9;

/// SQL words that are never column references.
const SQL_WORDS: [&str; 14] = [
    "and", "or", "not", "null", "case", "when", "then", "else", "end", "true", "false", "is",
    "like", "between",
];

/// Prefix every column reference in a blocking key expression with `side.`.
///
/// The config declares a blocking **key** — the value to block on, e.g.
/// `substr(family_name,1,4) || '|' || addr_postal`. The engine wants a join
/// **predicate**. Turning one into the other means qualifying the columns on
/// each side, which is what this does:
///
/// ```text
/// email                                  ->  l.email
/// substr(family_name,1,4) || '|' || zip  ->  substr(l.family_name,1,4) || '|' || l.zip
/// ```
///
/// An identifier is treated as a column unless it is immediately followed by
/// `(` (a function call) or is a SQL word. Single-quoted literals are skipped
/// wholesale, so a `'|'` separator — or any literal containing letters — is left
/// alone. That is the rule the committed model's hand-written blocking rules
/// follow, and `blocking_keys_become_join_predicates` pins it against them.
fn qualify(expr: &str, side: char) -> String {
    let bytes = expr.as_bytes();
    let mut out = String::with_capacity(expr.len() * 2);
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i] as char;
        // A string literal: copy through to the closing quote, doubled quotes
        // included, without looking for identifiers inside it.
        if c == '\'' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    // A doubled '' is an escaped quote, not the end.
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push_str(&expr[start..i]);
            continue;
        }
        // A double-quoted identifier: already explicit, qualify it as one token.
        if c == '"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'"' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            if start == 0 || bytes[start - 1] != b'.' {
                out.push(side);
                out.push('.');
            }
            out.push_str(&expr[start..i]);
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() {
                let ch = bytes[i] as char;
                if ch.is_ascii_alphanumeric() || ch == '_' {
                    i += 1;
                } else {
                    break;
                }
            }
            let word = &expr[start..i];
            // Already qualified (`l.foo`): neither half gets a prefix — the
            // alias because a `.` follows it, the column because a `.` precedes
            // it. Missing the alias half yields `l.l.foo`, which is how the
            // first version of this got it wrong.
            let follows_dot = start > 0 && bytes[start - 1] == b'.';
            let precedes_dot = expr[i..].starts_with('.');
            let already_qualified = follows_dot || precedes_dot;
            // A function call: the next non-space character is `(`.
            let is_call = expr[i..].trim_start().starts_with('(');
            if precedes_dot && (word == "l" || word == "r") {
                out.push(side);
            } else if already_qualified
                || is_call
                || SQL_WORDS.contains(&word.to_ascii_lowercase().as_str())
            {
                out.push_str(word);
            } else {
                out.push(side);
                out.push('.');
                out.push_str(word);
            }
            continue;
        }
        let character = expr[i..].chars().next().expect("valid UTF-8 boundary");
        out.push(character);
        i += character.len_utf8();
    }
    out
}

/// The conjuncts a constraints block adds to every blocking rule.
///
/// Returned as a list so the caller can `AND` them onto each rule and so each
/// one is individually testable. Empty when nothing is declared, which is what
/// keeps an existing config's compiled model unchanged.
///
/// Why blocking and not scoring: a constraint has to hold *before* similarity
/// is considered, and the only place that is literally true is candidate
/// generation. Enforcing it later would mean scoring pairs we have already
/// decided cannot match — slower, and a score that has to be overridden
/// afterwards tends to leak into something that reads it.
#[must_use]
pub fn constraint_conjuncts(constraints: &MatchConstraints) -> Vec<String> {
    let mut out = Vec::new();
    for column in &constraints.required_match {
        // Equal AND present on both sides. The NOT NULL half matters: without
        // it, two records that both lack a tax id would "agree" on it.
        out.push(format!(
            "(l.{column} = r.{column} AND l.{column} IS NOT NULL AND r.{column} IS NOT NULL)"
        ));
    }
    for column in &constraints.veto {
        // Tolerate missing, refuse conflicting. Written as NOT(conflict) so a
        // NULL on either side leaves the pair eligible.
        out.push(format!(
            "NOT (l.{column} IS NOT NULL AND r.{column} IS NOT NULL AND l.{column} <> r.{column})"
        ));
    }
    for column in &constraints.exclude_when_equal {
        // Related, not duplicate. A NULL key excludes nothing — records with no
        // household are not all in the same household.
        //
        // Both IS NOT NULL guards are load-bearing, and the second one is the
        // whole reason this reads the way it does. With only `l.{column} IS NOT
        // NULL`, a right-hand NULL makes `l.{column} = r.{column}` evaluate to
        // NULL, so the conjunct is `NOT (NULL AND TRUE)` = NULL — and a NULL
        // conjunct in a WHERE clause drops the pair. The rule was therefore
        // asymmetric in l and r: a record WITH a household could never be
        // compared against one WITHOUT, which is the opposite of what the
        // paragraph above promises. Blocking emits the pair in canonical key
        // order, so this deterministically lost one direction rather than
        // half-working by luck.
        out.push(format!(
            "NOT (l.{column} = r.{column} AND l.{column} IS NOT NULL AND r.{column} IS NOT NULL)"
        ));
    }
    out
}

/// Turn a declared blocking key into the join predicate the engine blocks on.
#[must_use]
pub fn blocking_predicate(expr: &str) -> String {
    format!("{} = {}", qualify(expr, 'l'), qualify(expr, 'r'))
}

/// One level's resolved SQL and label.
#[derive(Debug)]
struct Level {
    sql: String,
    label: String,
}

/// Quote a comparison column for the `_l`/`_r` sides the engine generates.
fn side(column: &str, suffix: char) -> String {
    format!("\"{column}_{suffix}\"")
}

/// The variants column `variant_match` reads, by entity type: the person
/// lexicon's `name_variants`, or the account schema's `company_variants`.
/// Both are `LIST(VARCHAR) NOT NULL` on their standardized records, filled by
/// standardize — hardcoding the person one compiled an account config that
/// then failed every run at predict (#662).
fn variants_column(entity_type: EntityType) -> &'static str {
    match entity_type {
        EntityType::Person => "name_variants",
        EntityType::Account => "company_variants",
    }
}

/// Parse the numeric argument of a parameterised token (`jaro_winkler:0.9`).
fn parameter(column: &str, level: &str) -> Result<String, CompileError> {
    level
        .split_once(':')
        .map(|(_, arg)| arg.trim().to_string())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| CompileError::BadLevelParameter {
            column: column.to_string(),
            level: level.to_string(),
            reason: "expected a value after ':'".to_string(),
        })
}

/// Resolve one declared level token to the SQL the engine runs.
///
/// Every token here is either read off the committed model (so compiling
/// reproduces it) or a derived-key comparator whose SQL is the obvious DuckDB
/// spelling. Nothing is invented silently: an unrecognised token is an error
/// rather than a level that quietly never fires, which is the failure mode the
/// free-string DSL had.
fn resolve_level(column: &str, token: &str, variants_col: &str) -> Result<Level, CompileError> {
    resolve_level_pair(column, column, token, variants_col)
}

/// [`resolve_level`] over a possibly-cross-field pair: `left` supplies the
/// `_l` column, `right` the `_r`. The same-column call is the ordinary path and
/// is byte-identical to what it produced before this function existed (the
/// `reproduces_committed_model` oracle asserts it); the cross-field call is how
/// a comparison group's level reaches `mobile` on the left against
/// `home_phone` on the right.
///
/// Errors are reported against `left`, which is the comparison's own column in
/// the same-column case and one member of the pool in the cross-field one.
fn resolve_level_pair(
    left: &str,
    right: &str,
    token: &str,
    variants_col: &str,
) -> Result<Level, CompileError> {
    let column = left;
    let (l, r) = (side(left, 'l'), side(right, 'r'));
    let unknown = || CompileError::UnknownLevel {
        column: column.to_string(),
        level: token.to_string(),
    };
    match token {
        "exact" => Ok(Level {
            sql: format!("{l} = {r}"),
            label: format!("Exact match on {column}"),
        }),
        // The variant array: nicknames (or company spellings) agree when the
        // variant sets intersect. Only meaningful for name columns, which is
        // why it is spelled as its own token rather than derived from the
        // column. WHICH variants column is the entity type's, resolved by the
        // caller — person `name_variants`, account `company_variants`.
        "variant_match" => {
            let (vl, vr) = (side(variants_col, 'l'), side(variants_col, 'r'));
            Ok(Level {
                sql: format!("array_length(list_intersect({vl}, {vr})) >= 1"),
                label: "Array intersection size >= 1".to_string(),
            })
        }
        // Email local part: catches one person with two domains.
        "username_exact" => Ok(Level {
            sql: format!("split_part({left}_l,'@',1) = split_part({right}_r,'@',1)"),
            label: format!("split_part({left}_l,'@',1) = split_part({right}_r,'@',1)"),
        }),
        // The other half: same employer, different person — weak evidence, which
        // is why it is a level a tenant opts into with a small weight rather than
        // something the engine assumes.
        "domain_exact" => Ok(Level {
            sql: format!("split_part({left}_l,'@',2) = split_part({right}_r,'@',2)"),
            label: format!("split_part({left}_l,'@',2) = split_part({right}_r,'@',2)"),
        }),
        "dob_same_year_month" => Ok(Level {
            sql: format!("date_trunc('month', {left}_l) = date_trunc('month', {right}_r)"),
            label: format!("date_trunc('month', {left}_l) = date_trunc('month', {right}_r)"),
        }),
        _ if token.starts_with("jaro_winkler:") => {
            let arg = parameter(column, token)?;
            let threshold: f64 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a number"),
            })?;
            if !(0.0..=1.0).contains(&threshold) {
                return Err(CompileError::BadLevelParameter {
                    column: column.to_string(),
                    level: token.to_string(),
                    reason: "a Jaro-Winkler threshold is between 0 and 1".to_string(),
                });
            }
            // Rendered the way the committed model renders it (`>= 0.9`, not
            // `>= 0.90`), so compiling reproduces that document's SQL exactly.
            let rendered = format!("{threshold}");
            Ok(Level {
                sql: format!("jaro_winkler_similarity({l}, {r}) >= {rendered}"),
                label: format!("Jaro-Winkler distance of {column} >= {rendered}"),
            })
        }
        _ if token.starts_with("levenshtein:") => {
            let arg = parameter(column, token)?;
            let max: u32 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a whole number of edits"),
            })?;
            Ok(Level {
                sql: format!("levenshtein({l}, {r}) <= {max}"),
                label: format!("Levenshtein distance of {column} <= {max}"),
            })
        }
        // A derived match key: compare only the first n characters. The matrix
        // calls this "first N characters"; it is how loose name spellings and
        // phone numbers with extensions are made comparable.
        _ if token.starts_with("first_n:") => {
            let arg = parameter(column, token)?;
            let n: u32 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a whole number of characters"),
            })?;
            if n == 0 {
                return Err(CompileError::BadLevelParameter {
                    column: column.to_string(),
                    level: token.to_string(),
                    reason: "comparing the first 0 characters would match everything".to_string(),
                });
            }
            Ok(Level {
                sql: format!("substr({l}, 1, {n}) = substr({r}, 1, {n})"),
                label: format!("First {n} characters of {column} agree"),
            })
        }
        _ if token.starts_with("date_within_days:") => {
            let arg = parameter(column, token)?;
            let days: u32 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a whole number of days"),
            })?;
            // A date is a real DATE in the standardized schema, so this is a
            // date difference rather than string arithmetic — which is the whole
            // point of a type-aware comparator. A birth date entered a day or
            // two out is a typo; the same two digits apart as text look nothing
            // alike to an edit-distance comparator.
            Ok(Level {
                sql: format!("abs(date_diff('day', {l}, {r})) <= {days}"),
                label: format!("{column} within {days} day(s)"),
            })
        }
        // The classic date-entry error: 03/14 and 14/03 are the same day written
        // in two conventions. String similarity cannot see it (the digits are
        // identical but in the wrong places) and a day-tolerance window cannot
        // either (they are months apart).
        "date_transposed" => Ok(Level {
            sql: format!(
                "extract(year from {l}) = extract(year from {r}) \
                 AND extract(month from {l}) = extract(day from {r}) \
                 AND extract(day from {l}) = extract(month from {r})"
            ),
            label: format!("{column} with day and month transposed"),
        }),
        _ if token.starts_with("numeric_within:") => {
            let arg = parameter(column, token)?;
            let tolerance: f64 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a number"),
            })?;
            if !tolerance.is_finite() || tolerance < 0.0 {
                return Err(CompileError::BadLevelParameter {
                    column: column.to_string(),
                    level: token.to_string(),
                    reason: "a tolerance must be finite and nonnegative".to_string(),
                });
            }
            Ok(Level {
                sql: format!(
                    "try_cast({l} AS DOUBLE) IS NOT NULL AND try_cast({r} AS DOUBLE) IS NOT NULL \
                     AND abs(try_cast({l} AS DOUBLE) - try_cast({r} AS DOUBLE)) <= {tolerance}"
                ),
                label: format!("{column} within {tolerance}"),
            })
        }
        _ if token.starts_with("numeric_within_pct:") => {
            let arg = parameter(column, token)?;
            let pct: f64 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a number"),
            })?;
            if !(0.0..=100.0).contains(&pct) {
                return Err(CompileError::BadLevelParameter {
                    column: column.to_string(),
                    level: token.to_string(),
                    reason: "a percentage tolerance is between 0 and 100".to_string(),
                });
            }
            // Relative closeness, for quantities whose scale varies: a 5%
            // tolerance means something on both a $50 and a $50,000 balance,
            // where an absolute one cannot. Guarded against a zero denominator.
            let fraction = pct / 100.0;
            Ok(Level {
                sql: format!(
                    "try_cast({l} AS DOUBLE) IS NOT NULL AND try_cast({r} AS DOUBLE) IS NOT NULL \
                     AND greatest(abs(try_cast({l} AS DOUBLE)), abs(try_cast({r} AS DOUBLE))) > 0 \
                     AND abs(try_cast({l} AS DOUBLE) - try_cast({r} AS DOUBLE)) \
                       / greatest(abs(try_cast({l} AS DOUBLE)), abs(try_cast({r} AS DOUBLE))) \
                       <= {fraction}"
                ),
                label: format!("{column} within {pct}%"),
            })
        }
        // Substring containment, either direction: "IBM" against "IBM Corp"
        // agrees. `contains(haystack, needle)` is strict about which argument
        // is which, so both orders are spelled out. The empty-string guard is
        // load-bearing — `contains(x, '')` is true for every x, which would
        // make a blank value agree with everything.
        "contains" => Ok(Level {
            sql: format!(
                "{l} <> '' AND {r} <> '' \
                 AND (contains({l}, {r}) OR contains({r}, {l}))"
            ),
            label: format!("One {column} value contains the other"),
        }),
        // The hour-granular half of the date tolerances, for TIMESTAMP
        // columns. The arithmetic goes through epoch seconds on purpose:
        // `date_diff('hour', …)` counts hour BOUNDARIES crossed, so 00:59
        // against 01:00 is "1 hour apart" there despite being one minute
        // apart — a tolerance that fires at a boundary but not a minute
        // earlier is not what a tolerance means.
        _ if token.starts_with("datetime_within_hours:") => {
            let arg = parameter(column, token)?;
            let hours: u32 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a whole number of hours"),
            })?;
            Ok(Level {
                sql: format!("abs(epoch({l}) - epoch({r})) <= {hours} * 3600"),
                label: format!("{column} within {hours} hour(s)"),
            })
        }
        // Great-circle distance over a "lat,lng" text column. There is no geo
        // type in the schema, so the single-column encoding IS the interface:
        // each side is split and try_cast, and a value that is not a parseable
        // point denies rather than errors — the contract `numeric_within`
        // already keeps.
        _ if token.starts_with("geo_within_km:") => {
            let arg = parameter(column, token)?;
            let km: f64 = arg.parse().map_err(|_| CompileError::BadLevelParameter {
                column: column.to_string(),
                level: token.to_string(),
                reason: format!("{arg:?} is not a number of kilometres"),
            })?;
            // `is_finite` first: NaN fails every comparison in Rust, so a bare
            // `km <= 0.0` would let it through — and in DuckDB NaN sorts above
            // every number, so `distance <= NaN` is TRUE for every pair: the
            // level that matches everything, not nothing.
            if !km.is_finite() || km <= 0.0 {
                return Err(CompileError::BadLevelParameter {
                    column: column.to_string(),
                    level: token.to_string(),
                    reason: "a radius must be a finite number greater than zero".to_string(),
                });
            }
            // Haversine; 6371.0088 km is the IUGG mean Earth radius. The
            // IS NOT NULL conjunction over all four try_casts is what makes
            // 'not-a-point' a deny instead of a failed query.
            Ok(Level {
                sql: format!(
                    "try_cast(split_part({l}, ',', 1) AS DOUBLE) IS NOT NULL \
                     AND try_cast(split_part({l}, ',', 2) AS DOUBLE) IS NOT NULL \
                     AND try_cast(split_part({r}, ',', 1) AS DOUBLE) IS NOT NULL \
                     AND try_cast(split_part({r}, ',', 2) AS DOUBLE) IS NOT NULL \
                     AND 2 * 6371.0088 * asin(sqrt( \
                       pow(sin(radians( \
                         try_cast(split_part({r}, ',', 1) AS DOUBLE) - \
                         try_cast(split_part({l}, ',', 1) AS DOUBLE))) / 2, 2) + \
                       cos(radians(try_cast(split_part({l}, ',', 1) AS DOUBLE))) * \
                       cos(radians(try_cast(split_part({r}, ',', 1) AS DOUBLE))) * \
                       pow(sin(radians( \
                         try_cast(split_part({r}, ',', 2) AS DOUBLE) - \
                         try_cast(split_part({l}, ',', 2) AS DOUBLE))) / 2, 2))) \
                     <= {km}"
                ),
                label: format!("{column} within {km} km"),
            })
        }
        // Compare a whole address by its PARSED components rather than as one
        // string. The standardizer already splits number / street / unit / city
        // / region / postal, and comparing them jointly is both stricter and
        // more forgiving than string distance: "1420 Judah St Apt 5" and
        // "1420 Judah Street #5" agree component-wise while looking only
        // moderately similar as text. Declared on any address column; the
        // components are the schema's, not that column's.
        "address_components" => Ok(Level {
            sql: "l.addr_number = r.addr_number AND l.addr_street = r.addr_street \
                  AND l.addr_postal = r.addr_postal \
                  AND l.addr_number IS NOT NULL AND l.addr_street IS NOT NULL"
                .to_string(),
            label: "Address number, street and postal code all agree".to_string(),
        }),
        _ => Err(unknown()),
    }
}

/// The m/u pair for a level that should contribute `bits` of log2 Bayes factor.
///
/// Anchors `BASE_P` (0.9) on whichever side of the ratio keeps *both* numbers inside
/// (0, 1), then derives the other from the target bits:
///
/// * evidence FOR a match (`bits >= 0`): `m = 0.9`, `u = m / 2^bits` — a true
///   match usually lands here and a random pair rarely does;
/// * evidence AGAINST (`bits < 0`): `u = 0.9`, `m = u * 2^bits` — the
///   mirror image.
///
/// Anchoring one fixed side instead would break the thing this mapping exists
/// for. Fixing `u` and deriving `m` upward hits the probability ceiling: at 20
/// and at 10 bits `m` clamps to the same value, so an exact level and a fuzzy
/// one come out *equally* weighted, which is precisely the ordering a weighted
/// model is supposed to express. (That is not hypothetical — the first version
/// did exactly this and `a_looser_level_is_worth_less_than_a_tighter_one`
/// caught it.)
///
/// Exposed because it is the whole of the weight→parameter mapping and deserves
/// to be tested directly.
#[must_use]
pub fn weights_to_probabilities(bits: f64) -> (f64, f64) {
    // `clamp` guards the extremes: 2^bits overflows to inf (or underflows to 0)
    // well outside any weight a config can declare, and a 0 probability would
    // make the log-odds infinite.
    const FLOOR: f64 = 1e-300;
    const CEIL: f64 = 0.999_999_999;
    if bits >= 0.0 {
        let u = (BASE_P / bits.exp2()).clamp(FLOOR, CEIL);
        (BASE_P, u)
    } else {
        let m = (BASE_P * bits.exp2()).clamp(FLOOR, CEIL);
        (m, BASE_P)
    }
}

/// Build the comparison for one declared column.
fn compile_comparison(
    column: &str,
    spec: &ComparisonSpec,
    weight: f64,
    options: &CompileOptions,
    variants_col: &str,
) -> Result<ComparisonJson, CompileError> {
    let tokens: Vec<&str> = spec.levels.iter().filter_map(|l| l.as_deref()).collect();
    if tokens.is_empty() {
        return Err(CompileError::NoLevels {
            column: column.to_string(),
        });
    }

    let mut levels: Vec<ComparisonLevelJson> = Vec::new();

    // The null level comes first, and what it means is the tenant's choice.
    //
    // `Never` is our default and the engine's existing behaviour: either side
    // missing means this field offers no evidence, so the pair is scored on the
    // other fields. DataGroomr defaults to treating two blanks as a match, which
    // its own users hit as a false-positive trap — a thousand records with no
    // phone number are not a thousand copies of one person.
    let (l, r) = (side(column, 'l'), side(column, 'r'));
    match spec.null_policy {
        NullPolicy::Never => levels.push(ComparisonLevelJson {
            sql_condition: format!("{l} IS NULL OR {r} IS NULL"),
            label_for_charts: Some(format!("{column} is NULL")),
            is_null_level: true,
            ..blank_level()
        }),
        NullPolicy::BothBlankMatches => {
            // A positive level, not a null level: two blanks are treated as
            // agreement, and so must carry a weight and be visible in the
            // waterfall as the evidence it is.
            levels.push(ComparisonLevelJson {
                sql_condition: format!("{l} IS NULL AND {r} IS NULL"),
                label_for_charts: Some(format!("{column} blank on both sides")),
                ..weighted_level(weight / f64::from(u32::try_from(tokens.len() + 1).unwrap_or(1)))
            });
            // One side blank still offers no evidence.
            levels.push(ComparisonLevelJson {
                sql_condition: format!("{l} IS NULL OR {r} IS NULL"),
                label_for_charts: Some(format!("{column} is NULL")),
                is_null_level: true,
                ..blank_level()
            });
        }
        NullPolicy::EitherBlankMatches => levels.push(ComparisonLevelJson {
            sql_condition: format!("{l} IS NULL OR {r} IS NULL"),
            label_for_charts: Some(format!("{column} blank on either side")),
            ..weighted_level(weight / f64::from(u32::try_from(tokens.len() + 1).unwrap_or(1)))
        }),
    }

    // Declared levels, most specific first — the order they are written in.
    // Level i of n earns the share (n - i) / n of the field's agreement bits, so
    // a looser comparator is worth strictly less than a tighter one without the
    // tenant having to say so.
    let n = tokens.len() as f64;
    for (i, token) in tokens.iter().enumerate() {
        let resolved = resolve_level(column, token, variants_col)?;
        let share = (n - i as f64) / n;
        let bits = options.full_agreement_bits * (weight / 100.0) * share;
        let tf_column = if spec.tf && i == 0 {
            // TF adjustment belongs on the exact level: it is what makes a
            // common surname weaker evidence than a rare one. Only the most
            // specific level, matching the committed model.
            Some(column.to_string())
        } else {
            None
        };
        levels.push(ComparisonLevelJson {
            sql_condition: resolved.sql,
            label_for_charts: Some(resolved.label),
            tf_adjustment_column: tf_column,
            ..weighted_level(bits)
        });
    }

    // And the catch-all. Disagreement is evidence against the pair.
    let against = -options.full_agreement_bits * (weight / 100.0) * options.disagreement_ratio;
    levels.push(ComparisonLevelJson {
        sql_condition: "ELSE".to_string(),
        label_for_charts: Some("All other comparisons".to_string()),
        ..weighted_level(against)
    });

    Ok(ComparisonJson {
        output_column_name: column.to_string(),
        comparison_levels: levels,
        comparison_description: Some(format!("{column} (compiled from the tenant config)")),
        extra: serde_json::Map::new(),
    })
}

/// Level tokens that can be resolved over an arbitrary pair of columns.
/// `variant_match` reads the entity type's fixed variants column and
/// `address_components` the schema's fixed `addr_*` columns, so neither has a
/// pairwise reading — in a group they are refused rather than silently
/// comparing the wrong thing.
fn group_capable(token: &str) -> bool {
    !matches!(token, "variant_match" | "address_components")
}

/// The `col IS NULL` conjunction over one side of a pool: every member missing.
fn all_blank(attrs: &[String], suffix: char) -> String {
    attrs
        .iter()
        .map(|a| format!("{} IS NULL", side(a, suffix)))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// One group level's SQL: the token resolved over every (left, right) pair of
/// the pool, OR'd — any member on the left against any member on the right,
/// the diagonal included, because two records that both carry the value in
/// `mobile` must agree too.
fn resolve_group_level(
    name: &str,
    attrs: &[String],
    token: &str,
    variants_col: &str,
) -> Result<Level, CompileError> {
    if !group_capable(token) {
        return Err(CompileError::LevelNotGroupCapable {
            group: name.to_string(),
            level: token.to_string(),
        });
    }
    let mut arms = Vec::with_capacity(attrs.len() * attrs.len());
    for a in attrs {
        for b in attrs {
            arms.push(resolve_level_pair(a, b, token, variants_col)?.sql);
        }
    }
    Ok(Level {
        sql: format!("({})", arms.join(" OR ")),
        label: format!("{token} on any pair of ({})", attrs.join(", ")),
    })
}

/// The blocking rule a group adds: cross-field agreement must be able to
/// GENERATE the candidate, not only score it, or a pair whose values sit in
/// different columns is never seen. One rule, the OR of the cross-product
/// equalities — appended after the declared rules so their recall is unchanged
/// (the engine's match-key dedup excludes pairs an earlier rule already found).
#[must_use]
pub fn group_blocking_predicate(attrs: &[String]) -> String {
    let mut arms = Vec::with_capacity(attrs.len() * attrs.len());
    for a in attrs {
        for b in attrs {
            arms.push(format!("l.{a} = r.{b}"));
        }
    }
    format!("({})", arms.join(" OR "))
}

/// Build the pooled comparison for one declared group. Mirrors
/// `compile_comparison`'s structure — null level first, declared levels
/// strongest-first, ELSE catch-all — so a group reads the same in the evidence
/// waterfall as any per-column comparison.
fn compile_group(
    name: &str,
    spec: &ComparisonGroupSpec,
    weight: f64,
    options: &CompileOptions,
    variants_col: &str,
) -> Result<ComparisonJson, CompileError> {
    if spec.tf {
        return Err(CompileError::GroupTfUnsupported {
            group: name.to_string(),
        });
    }
    if spec.attributes.len() < 2 {
        return Err(CompileError::GroupTooSmall {
            group: name.to_string(),
            count: spec.attributes.len(),
        });
    }
    let tokens: Vec<&str> = spec.levels.iter().filter_map(|l| l.as_deref()).collect();
    if tokens.is_empty() {
        return Err(CompileError::GroupNoLevels {
            group: name.to_string(),
        });
    }
    let attrs = &spec.attributes;

    let mut levels: Vec<ComparisonLevelJson> = Vec::new();
    // The pool's null semantics, per attribute rather than per column: a side
    // whose members are ALL missing offers no evidence (`Never`), and the two
    // blank-matches policies extend it the same way they do per column — the
    // agreement level precedes the null level, and the CASE's first-match-wins
    // order is what keeps them disjoint.
    let left_blank = all_blank(attrs, 'l');
    let right_blank = all_blank(attrs, 'r');
    match spec.null_policy {
        NullPolicy::Never => levels.push(ComparisonLevelJson {
            sql_condition: format!("({left_blank}) OR ({right_blank})"),
            label_for_charts: Some(format!("{name} is NULL on every member of a side")),
            is_null_level: true,
            ..blank_level()
        }),
        NullPolicy::BothBlankMatches => {
            levels.push(ComparisonLevelJson {
                sql_condition: format!("({left_blank}) AND ({right_blank})"),
                label_for_charts: Some(format!("{name} blank on every member of both sides")),
                ..weighted_level(weight / f64::from(u32::try_from(tokens.len() + 1).unwrap_or(1)))
            });
            levels.push(ComparisonLevelJson {
                sql_condition: format!("({left_blank}) OR ({right_blank})"),
                label_for_charts: Some(format!("{name} is NULL on every member of a side")),
                is_null_level: true,
                ..blank_level()
            });
        }
        NullPolicy::EitherBlankMatches => levels.push(ComparisonLevelJson {
            sql_condition: format!("({left_blank}) OR ({right_blank})"),
            label_for_charts: Some(format!("{name} blank on every member of either side")),
            ..weighted_level(weight / f64::from(u32::try_from(tokens.len() + 1).unwrap_or(1)))
        }),
    }

    let n = tokens.len() as f64;
    for (i, token) in tokens.iter().enumerate() {
        let resolved = resolve_group_level(name, attrs, token, variants_col)?;
        let share = (n - i as f64) / n;
        let bits = options.full_agreement_bits * (weight / 100.0) * share;
        levels.push(ComparisonLevelJson {
            sql_condition: resolved.sql,
            label_for_charts: Some(resolved.label),
            ..weighted_level(bits)
        });
    }

    let against = -options.full_agreement_bits * (weight / 100.0) * options.disagreement_ratio;
    levels.push(ComparisonLevelJson {
        sql_condition: "ELSE".to_string(),
        label_for_charts: Some("All other comparisons".to_string()),
        ..weighted_level(against)
    });

    Ok(ComparisonJson {
        output_column_name: name.to_string(),
        comparison_levels: levels,
        comparison_description: Some(format!(
            "{name} (cross-field group over {}, compiled from the tenant config)",
            attrs.join(", ")
        )),
        extra: serde_json::Map::new(),
    })
}

/// A level with no learned parameters — the null level, which carries none.
fn blank_level() -> ComparisonLevelJson {
    ComparisonLevelJson {
        sql_condition: String::new(),
        label_for_charts: None,
        m_probability: None,
        u_probability: None,
        // Declared, not estimated: pin them so a later training pass has to
        // mint a new version rather than silently moving this model's numbers.
        fix_m_probability: true,
        fix_u_probability: true,
        is_null_level: false,
        tf_adjustment_column: None,
        tf_adjustment_weight: None,
        tf_minimum_u_value: None,
        disable_tf_exact_match_detection: false,
        extra: serde_json::Map::new(),
    }
}

/// A level whose m/u are derived from a target log2 Bayes factor.
fn weighted_level(bits: f64) -> ComparisonLevelJson {
    let (m, u) = weights_to_probabilities(bits);
    ComparisonLevelJson {
        m_probability: Some(m),
        u_probability: Some(u),
        ..blank_level()
    }
}

/// Refuse a score scale that would compile a model nobody wants.
///
/// Checked in `compile_with` rather than at config load, for the same reason
/// `resolve_weights` is: this is where the numbers are consumed, the existing
/// `WeightOutOfRange` sets the precedent, and the publish handler already
/// surfaces a `CompileError` as a 422 — so a bad scale is refused at the publish
/// that introduced it rather than quietly producing a model that never merges.
///
/// The upper bound on bits is deliberately generous rather than tight. The
/// calibrating grid search found 120 bits already merging distinct people, so
/// anything far above that is a mistake — but the right value is corpus-
/// dependent and this has no corpus, so it refuses only the absurd and leaves
/// the judgement to `er train`'s measurement.
fn check_scale(options: &CompileOptions) -> Result<(), CompileError> {
    if !(options.full_agreement_bits.is_finite() && options.full_agreement_bits > 0.0) {
        return Err(CompileError::ScaleOutOfRange {
            field: "full_agreement_bits",
            value: format!("{}", options.full_agreement_bits),
            range: "0 exclusive to 1000",
            reason: "at zero no pair ever accumulates enough evidence to merge, and the run \
                     reports no duplicates rather than a miscalibration",
        });
    }
    if options.full_agreement_bits > 1000.0 {
        return Err(CompileError::ScaleOutOfRange {
            field: "full_agreement_bits",
            value: format!("{}", options.full_agreement_bits),
            range: "0 exclusive to 1000",
            reason: "the calibrating grid search found 120 bits already merging distinct \
                     records, so this would merge the whole corpus",
        });
    }
    if !(options.disagreement_ratio.is_finite() && options.disagreement_ratio >= 0.0) {
        return Err(CompileError::ScaleOutOfRange {
            field: "disagreement_ratio",
            value: format!("{}", options.disagreement_ratio),
            range: "0 to 1 inclusive",
            reason: "a negative cost would make a MISMATCHED field evidence in favour of the \
                     pair, so the model would work backwards",
        });
    }
    if options.disagreement_ratio > 1.0 {
        return Err(CompileError::ScaleOutOfRange {
            field: "disagreement_ratio",
            value: format!("{}", options.disagreement_ratio),
            range: "0 to 1 inclusive",
            reason: "above 1 a single mismatch outweighs the agreement it is weighed against, \
                     so no record with one bad field can ever match",
        });
    }
    Ok(())
}

/// Resolve each comparison's and each group's weight: the declared ones if any
/// are declared, otherwise an equal share over the UNION. A group is one
/// comparison for scoring, so it draws from the same 100 — a group declared
/// beside per-column comparisons with no weights anywhere shares equally with
/// them.
fn resolve_weights(
    comparisons: &BTreeMap<String, ComparisonSpec>,
    groups: &BTreeMap<String, ComparisonGroupSpec>,
) -> Result<BTreeMap<String, f64>, CompileError> {
    let declared: Vec<(&String, f64)> = comparisons
        .iter()
        .filter_map(|(c, s)| s.weight.map(|w| (c, w)))
        .chain(groups.iter().filter_map(|(g, s)| s.weight.map(|w| (g, w))))
        .collect();
    let count = comparisons.len() + groups.len();
    if declared.is_empty() {
        // DataGroomr's default too: 100/N each.
        let share = 100.0 / count as f64;
        return Ok(comparisons
            .keys()
            .chain(groups.keys())
            .map(|c| (c.clone(), share))
            .collect());
    }
    for (column, weight) in &declared {
        if !(0.0..=100.0).contains(weight) {
            return Err(CompileError::WeightOutOfRange {
                column: (*column).clone(),
                weight: format!("{weight}"),
            });
        }
    }
    // Every comparison and group must be weighted once any is: a silent 0 for
    // the ones left out would quietly drop fields from the model.
    let total: f64 = declared.iter().map(|(_, w)| *w).sum();
    if declared.len() != count || (total - 100.0).abs() > 0.001 {
        return Err(CompileError::WeightsNotHundred {
            total: format!("{total}"),
        });
    }
    Ok(declared.into_iter().map(|(c, w)| (c.clone(), w)).collect())
}

/// A compiled model, with the notes a reviewer needs to judge it.
#[derive(Debug)]
pub struct Compiled {
    /// The settings document, ready to store as a model version.
    pub model_json: String,
    /// What the compiler decided that the config did not say outright.
    pub notes: Vec<String>,
}

/// Compile a tenant config into the settings document the engine loads.
///
/// # Errors
/// Returns [`CompileError`] when a declared level is unknown or malformed, a
/// comparison declares no levels, or the declared weights do not total 100.
pub fn compile(config: &Config) -> Result<Compiled, CompileError> {
    compile_with(config, &CompileOptions::from_config(config))
}

/// Compile with an explicit scale. See [`CompileOptions`].
///
/// # Errors
/// As [`compile`].
pub fn compile_with(config: &Config, options: &CompileOptions) -> Result<Compiled, CompileError> {
    check_scale(options)?;
    // A group and a comparison of the same name would both compile to a
    // comparison with that `output_column_name`, and the model would carry two
    // gamma columns for it.
    for name in config.comparison_groups.keys() {
        if config.comparisons.contains_key(name) {
            return Err(CompileError::GroupNameCollision { name: name.clone() });
        }
    }
    let weights = resolve_weights(&config.comparisons, &config.comparison_groups)?;
    let mut conjuncts = constraint_conjuncts(&config.constraints);
    // The hierarchy exclusion's conjunct and its settings block travel
    // TOGETHER: the conjunct reads the `__dedupe__hierarchy_ancestors` closure,
    // and the block is what tells the engine to materialize it — a model
    // carrying one without the other fails its first blocking pass. The
    // DEFAULT is exclusion: declaring the hierarchy turns it on, and
    // `include_parent_child: true` is the recorded opt-out.
    let hierarchy: Option<HierarchyJson> = match &config.constraints.exclude_hierarchy {
        Some(h) => {
            if h.parent.is_empty()
                || !h
                    .parent
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return Err(CompileError::BadHierarchyParent {
                    key: h.parent.clone(),
                });
            }
            if h.include_parent_child {
                None
            } else {
                conjuncts.push(dedupe_core::stages::hierarchy::exclusion_conjunct());
                Some(HierarchyJson {
                    parent_metadata_key: h.parent.clone(),
                    max_depth: HIERARCHY_MAX_DEPTH,
                })
            }
        }
        None => None,
    };
    let mut notes = Vec::new();
    if config.comparisons.values().all(|s| s.weight.is_none())
        && config
            .comparison_groups
            .values()
            .all(|s| s.weight.is_none())
    {
        let count = config.comparisons.len() + config.comparison_groups.len();
        notes.push(format!(
            "no weights declared: the {count} comparison(s) share the score equally ({:.1}% each)",
            100.0 / count as f64
        ));
    }

    // The scale, stated rather than left implicit. It defaults by `entity_type`
    // (#663): 60 for persons, calibrated on the person reference model, and 44
    // for accounts, bounded by two account corpora with declared truth — the
    // account reference model's own 21.8 is a lower bound that misses true
    // duplicates (`tests/score_scale_calibration.rs`, `er-cli/tests/acct_e2e.rs`).
    //
    // The compiler cannot tell which is right for a given corpus, because only a
    // trained model can. So it records the assumption it made, and `er train`
    // reports what the corpus actually measures — which is the pairing that lets
    // a tenant notice the gap at all.
    // Declared or defaulted is the part worth distinguishing: a reader of the
    // compiled model otherwise cannot tell a deliberate scale from an inherited
    // one, and those warrant different amounts of trust.
    let provenance = if config.thresholds.full_agreement_bits.is_some()
        || config.thresholds.disagreement_ratio.is_some()
    {
        "declared by this config"
    } else if config.entity_type == er_config::EntityType::Account {
        "the account default, bounded by two account corpora with declared truth (acct_10, \
         acct_16) and assuming a near-match level on domain_norm and auto_merge 0.99 — not a \
         measurement of your data; `er train` reports the bits your own corpus supports, and \
         `thresholds.full_agreement_bits` is where to set them"
    } else {
        "a global default calibrated on the person reference model, not a measurement of your \
         data — `er train` reports the bits your own corpus supports, and \
         `thresholds.full_agreement_bits` is where to set them"
    };
    notes.push(format!(
        "score scale: a field at full agreement is worth {:.0} bits of evidence, divided among \
         the {} comparison(s), and a disagreement costs {:.0}% of what an agreement earns. This \
         is {provenance}",
        options.full_agreement_bits,
        config.comparisons.len() + config.comparison_groups.len(),
        options.disagreement_ratio * 100.0
    ));

    let mut comparisons = Vec::new();
    let variants_col = variants_column(config.entity_type);
    for (column, spec) in &config.comparisons {
        let weight = weights.get(column).copied().unwrap_or(0.0);
        comparisons.push(compile_comparison(
            column,
            spec,
            weight,
            options,
            variants_col,
        )?);
        if spec.null_policy != NullPolicy::Never {
            notes.push(format!(
                "comparisons.{column} treats blanks as evidence ({:?}); the default is to treat a \
                 missing value as no evidence at all",
                spec.null_policy
            ));
        }
    }
    for (name, spec) in &config.comparison_groups {
        let weight = weights.get(name).copied().unwrap_or(0.0);
        comparisons.push(compile_group(name, spec, weight, options, variants_col)?);
        notes.push(format!(
            "comparison_groups.{name} pools {} attributes ({}); any member on one record \
             compares against every member on the other, and the group also adds a blocking \
             rule so a cross-field agreement can generate the candidate",
            spec.attributes.len(),
            spec.attributes.join(", ")
        ));
        if spec.null_policy != NullPolicy::Never {
            notes.push(format!(
                "comparison_groups.{name} treats an all-blank pool as evidence ({:?}); the \
                 default is to treat it as no evidence at all",
                spec.null_policy
            ));
        }
    }

    let mut blocking_rules: Vec<BlockingRuleJson> = config
        .blocking
        .iter()
        .map(|b| BlockingRuleJson::Detailed {
            blocking_rule: {
                let mut parts = vec![blocking_predicate(&b.expr)];
                parts.extend(conjuncts.iter().cloned());
                parts.join(" AND ")
            },
            sql_dialect: Some("duckdb".to_string()),
            // No array-valued blocking keys from the config DSL yet: a
            // declared key is a scalar expression. `arrays_to_explode` is
            // how a model blocks on a list column, which is model-JSON-only
            // until the DSL grows a token for it.
            arrays_to_explode: Vec::new(),
            extra: serde_json::Map::new(),
        })
        .collect();
    // Group rules come AFTER the declared ones: the engine's match-key dedup
    // excludes pairs an earlier rule already found, so the group's rule adds
    // only the cross-field pairs no declared rule reaches — the declared
    // rules' recall is unchanged, and a config with no groups compiles
    // byte-identically.
    //
    // Every group reaching this loop has already compiled, so every one is
    // valid — `compile_group` refused the others.
    for spec in config.comparison_groups.values() {
        let mut parts = vec![group_blocking_predicate(&spec.attributes)];
        parts.extend(conjuncts.iter().cloned());
        blocking_rules.push(BlockingRuleJson::Detailed {
            blocking_rule: parts.join(" AND "),
            sql_dialect: Some("duckdb".to_string()),
            arrays_to_explode: Vec::new(),
            extra: serde_json::Map::new(),
        });
    }

    let settings = SettingsJson {
        link_type: LinkType::DedupeOnly,
        probability_two_random_records_match: 0.0001,
        retain_matching_columns: true,
        retain_intermediate_calculation_columns: false,
        additional_columns_to_retain: Vec::new(),
        sql_dialect: Some("duckdb".to_string()),
        linker_uid: None,
        comparator_algorithm_version: Some(COMPARATOR_ALGORITHM_VERSION),
        hierarchy,
        em_convergence: 0.0001,
        max_iterations: 25,
        match_weight_column_prefix: "mw_".to_string(),
        term_frequency_adjustment_column_prefix: "tf_".to_string(),
        comparison_vector_value_column_prefix: "gamma_".to_string(),
        unique_id_column_name: "record_key".to_string(),
        source_dataset_column_name: "source_dataset".to_string(),
        blocking_rules_to_generate_predictions: blocking_rules,
        comparisons,
        extra: serde_json::Map::new(),
    };
    let model_json = serde_json::to_string_pretty(&settings)
        .expect("a SettingsJson built here always serializes");
    if !conjuncts.is_empty() {
        notes.push(format!(
            "{} hard constraint(s) are enforced during candidate generation, so a violating pair \
             is never scored at all: {}",
            conjuncts.len(),
            conjuncts.join(" AND ")
        ));
    }
    notes.push(
        "parameters are DECLARED, not estimated: every level is pinned (fix_m/fix_u) so a later \
         training pass mints a new version instead of moving this one's numbers"
            .to_string(),
    );
    Ok(Compiled { model_json, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constraints_compile_to_candidate_conjuncts() {
        // Nothing declared -> nothing added, which is what leaves an existing
        // config's compiled model untouched.
        assert_eq!(constraint_conjuncts(&MatchConstraints::default()).len(), 0);

        // required_match: equal AND present. The presence half matters — without
        // it two records that both lack a tax id would "agree" on it.
        let required = MatchConstraints {
            required_match: vec!["tax_id".to_string()],
            ..MatchConstraints::default()
        };
        assert_eq!(
            constraint_conjuncts(&required),
            vec![
                "(l.tax_id = r.tax_id AND l.tax_id IS NOT NULL AND r.tax_id IS NOT NULL)"
                    .to_string()
            ]
        );

        // veto: tolerate missing, refuse conflicting.
        let veto = MatchConstraints {
            veto: vec!["ssn".to_string()],
            ..MatchConstraints::default()
        };
        assert_eq!(
            constraint_conjuncts(&veto),
            vec!["NOT (l.ssn IS NOT NULL AND r.ssn IS NOT NULL AND l.ssn <> r.ssn)".to_string()]
        );

        // exclude_when_equal: related, not duplicate.
        let exclude = MatchConstraints {
            exclude_when_equal: vec!["household_id".to_string()],
            ..MatchConstraints::default()
        };
        assert_eq!(
            constraint_conjuncts(&exclude),
            vec![
                "NOT (l.household_id = r.household_id AND l.household_id IS NOT NULL AND \
                 r.household_id IS NOT NULL)"
                    .to_string()
            ]
        );

        // All three column forms at once, in declaration order. The hierarchy
        // exclusion is deliberately absent here: its conjunct is composed in
        // `compile_with` beside the settings block it cannot work without, and
        // `tests/hierarchy_exclusion.rs` owns that pairing.
        let all = MatchConstraints {
            required_match: vec!["tax_id".to_string()],
            veto: vec!["ssn".to_string()],
            exclude_when_equal: vec!["household_id".to_string()],
            exclude_hierarchy: None,
        };
        assert_eq!(constraint_conjuncts(&all).len(), 3);
    }

    #[test]
    fn a_veto_tolerates_a_missing_value_but_not_a_conflicting_one() {
        // The semantic difference between veto and required_match, stated as the
        // truth table the SQL has to produce. Evaluated here as plain logic
        // rather than through DuckDB, which the lake e2e does.
        let veto = |l: Option<&str>, r: Option<&str>| -> bool {
            // NOT (l IS NOT NULL AND r IS NOT NULL AND l <> r)
            !(l.is_some() && r.is_some() && l != r)
        };
        assert!(veto(None, None), "both missing: eligible");
        assert!(veto(Some("1"), None), "one missing: eligible");
        assert!(veto(Some("1"), Some("1")), "agreeing: eligible");
        assert!(!veto(Some("1"), Some("2")), "conflicting: vetoed");

        let required =
            |l: Option<&str>, r: Option<&str>| -> bool { l.is_some() && r.is_some() && l == r };
        assert!(!required(None, None), "both missing: NOT a candidate");
        assert!(!required(Some("1"), None), "one missing: NOT a candidate");
        assert!(required(Some("1"), Some("1")), "agreeing: candidate");
        assert!(
            !required(Some("1"), Some("2")),
            "conflicting: not a candidate"
        );
    }

    #[test]
    fn blocking_keys_become_join_predicates() {
        // The simple case: a bare column.
        assert_eq!(blocking_predicate("email"), "l.email = r.email");
        // The committed config's compound keys, which are the real test: the
        // function name must not be qualified, and the '|' literal must be left
        // exactly alone.
        assert_eq!(
            blocking_predicate("substr(family_name,1,4) || '|' || addr_postal"),
            "substr(l.family_name,1,4) || '|' || l.addr_postal = \
             substr(r.family_name,1,4) || '|' || r.addr_postal"
        );
        assert_eq!(
            blocking_predicate("birth_date || '|' || substr(given_name,1,3)"),
            "l.birth_date || '|' || substr(l.given_name,1,3) = \
             r.birth_date || '|' || substr(r.given_name,1,3)"
        );
    }

    #[test]
    fn qualifying_leaves_literals_keywords_and_calls_alone() {
        // A literal containing letters must survive untouched — this is the case
        // a naive identifier regex gets wrong.
        assert_eq!(
            qualify("email || 'at home' || city", 'l'),
            "l.email || 'at home' || l.city"
        );
        // An escaped quote inside a literal does not end it.
        assert_eq!(qualify("x || 'it''s' || y", 'l'), "l.x || 'it''s' || l.y");
        // SQL words are not columns.
        assert_eq!(
            qualify("a IS NOT NULL AND b", 'r'),
            "r.a IS NOT NULL AND r.b"
        );
        // Nested calls: only the arguments are columns.
        assert_eq!(
            qualify("upper(trim(given_name))", 'l'),
            "upper(trim(l.given_name))"
        );
        // A double-quoted identifier is qualified as one token.
        assert_eq!(qualify("\"email\"", 'l'), "l.\"email\"");
        // A declared side alias must be rewritten for each side of the join.
        assert_eq!(qualify("l.email", 'l'), "l.email");
        assert_eq!(qualify("l.email", 'r'), "r.email");
        assert_eq!(blocking_predicate("l.email"), "l.email = r.email");
        assert_eq!(
            blocking_predicate("r.\"a\"\"b\" || 'München'"),
            "l.\"a\"\"b\" || 'München' = r.\"a\"\"b\" || 'München'"
        );
        assert_eq!(
            blocking_predicate("\"a\"\"b\" || 'München'"),
            "l.\"a\"\"b\" || 'München' = r.\"a\"\"b\" || 'München'"
        );
    }

    #[test]
    fn bits_map_monotonically_to_the_bayes_factor() {
        // The whole point of the weight knob: more weight, more evidence.
        let (m1, u1) = weights_to_probabilities(2.0);
        let (m2, u2) = weights_to_probabilities(8.0);
        assert!((m1 / u1).log2() < (m2 / u2).log2());
        assert!((((m1 / u1).log2()) - 2.0).abs() < 1e-9);
        assert!((((m2 / u2).log2()) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn probabilities_stay_probabilities_at_the_extremes() {
        for bits in [-40.0, -1.0, 0.0, 1.0, 20.0, 200.0] {
            let (m, u) = weights_to_probabilities(bits);
            assert!(m > 0.0 && m < 1.0, "m out of range at {bits} bits: {m}");
            assert!(u > 0.0 && u < 1.0, "u out of range at {bits} bits: {u}");
        }
    }

    #[test]
    fn an_unknown_level_is_an_error_not_a_level_that_never_fires() {
        let err = resolve_level("email", "soundex", "name_variants").unwrap_err();
        assert!(matches!(err, CompileError::UnknownLevel { .. }));
        // And the message tells the author what they can write instead.
        assert!(err.to_string().contains("jaro_winkler"));
        for token in ["contains", "datetime_within_hours", "geo_within_km"] {
            assert!(
                err.to_string().contains(token),
                "the known-comparator list must name {token}: {err}"
            );
        }
    }

    #[test]
    fn parameterised_levels_validate_their_argument() {
        for tolerance in ["numeric_within:0", "numeric_within:2.5"] {
            assert!(
                resolve_level("amount", tolerance, "name_variants").is_ok(),
                "{tolerance} must remain valid"
            );
        }
        assert!(matches!(
            resolve_level("family_name", "jaro_winkler:nope", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("family_name", "jaro_winkler:1.5", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("family_name", "first_n:0", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("family_name", "jaro_winkler:", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("created_at", "datetime_within_hours:soon", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("created_at", "datetime_within_hours:", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        // A radius of zero matches only identical points, and a negative one
        // matches nothing — both are a config typo, refused like first_n:0.
        assert!(matches!(
            resolve_level("geo", "geo_within_km:0", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("geo", "geo_within_km:-5", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("geo", "geo_within_km:nearby", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        // NaN and infinity are valid f64 parses, and in DuckDB NaN sorts above
        // every number — a NaN radius would match EVERY pair. Refused here.
        assert!(matches!(
            resolve_level("geo", "geo_within_km:NaN", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
        assert!(matches!(
            resolve_level("geo", "geo_within_km:inf", "name_variants").unwrap_err(),
            CompileError::BadLevelParameter { .. }
        ));
    }

    #[test]
    fn the_committed_models_level_sql_is_what_the_tokens_render() {
        // These exact strings are read off fixtures/static/model_test_v1.json.
        // If the renderer drifts from them, compiling the committed config stops
        // reproducing the committed model — which tests/compile.rs then fails.
        assert_eq!(
            resolve_level("given_name", "exact", "name_variants")
                .unwrap()
                .sql,
            "\"given_name_l\" = \"given_name_r\""
        );
        assert_eq!(
            resolve_level("given_name", "jaro_winkler:0.90", "name_variants")
                .unwrap()
                .sql,
            "jaro_winkler_similarity(\"given_name_l\", \"given_name_r\") >= 0.9"
        );
        assert_eq!(
            resolve_level("given_name", "variant_match", "name_variants")
                .unwrap()
                .sql,
            "array_length(list_intersect(\"name_variants_l\", \"name_variants_r\")) >= 1"
        );
        // The account spelling of the same level: the variants column follows
        // the entity type — this exact string is read off
        // fixtures/static/acct_model_v1.json, byte for byte.
        assert_eq!(
            resolve_level("company_name_norm", "variant_match", "company_variants")
                .unwrap()
                .sql,
            "array_length(list_intersect(\"company_variants_l\", \"company_variants_r\")) >= 1"
        );
        assert_eq!(
            resolve_level("email", "username_exact", "name_variants")
                .unwrap()
                .sql,
            "split_part(email_l,'@',1) = split_part(email_r,'@',1)"
        );
        assert_eq!(
            resolve_level("birth_date", "dob_same_year_month", "name_variants")
                .unwrap()
                .sql,
            "date_trunc('month', birth_date_l) = date_trunc('month', birth_date_r)"
        );
    }

    #[test]
    fn weights_must_total_a_hundred_once_any_is_declared() {
        let spec = |weight: Option<f64>| ComparisonSpec {
            levels: vec![Some("exact".to_string())],
            tf: false,
            weight,
            null_policy: NullPolicy::Never,
        };
        let no_groups = BTreeMap::new();
        // None declared -> equal shares.
        let equal: BTreeMap<String, ComparisonSpec> =
            [("a".to_string(), spec(None)), ("b".to_string(), spec(None))].into();
        assert_eq!(
            resolve_weights(&equal, &no_groups).unwrap(),
            [("a".to_string(), 50.0), ("b".to_string(), 50.0)].into()
        );

        // Declared and totalling 100 -> taken as written.
        let declared: BTreeMap<String, ComparisonSpec> = [
            ("a".to_string(), spec(Some(70.0))),
            ("b".to_string(), spec(Some(30.0))),
        ]
        .into();
        assert_eq!(
            resolve_weights(&declared, &no_groups).unwrap(),
            [("a".to_string(), 70.0), ("b".to_string(), 30.0)].into()
        );

        // Declared but not totalling 100 -> refused, with the total named.
        let wrong: BTreeMap<String, ComparisonSpec> = [
            ("a".to_string(), spec(Some(70.0))),
            ("b".to_string(), spec(Some(20.0))),
        ]
        .into();
        let err = resolve_weights(&wrong, &no_groups).unwrap_err();
        assert!(err.to_string().contains("90"), "{err}");

        // Partially declared -> refused too: the undeclared field would
        // otherwise silently fall out of the model.
        let partial: BTreeMap<String, ComparisonSpec> = [
            ("a".to_string(), spec(Some(100.0))),
            ("b".to_string(), spec(None)),
        ]
        .into();
        assert!(resolve_weights(&partial, &no_groups).is_err());
    }

    #[test]
    fn group_weights_share_the_same_hundred() {
        let spec = |weight: Option<f64>| ComparisonSpec {
            levels: vec![Some("exact".to_string())],
            tf: false,
            weight,
            null_policy: NullPolicy::Never,
        };
        let group = |weight: Option<f64>| ComparisonGroupSpec {
            attributes: vec!["mobile".to_string(), "home_phone".to_string()],
            levels: vec![Some("exact".to_string())],
            tf: false,
            weight,
            null_policy: NullPolicy::Never,
        };

        // None declared anywhere -> equal shares over the union.
        let comparisons: BTreeMap<String, ComparisonSpec> =
            [("a".to_string(), spec(None)), ("b".to_string(), spec(None))].into();
        let groups: BTreeMap<String, ComparisonGroupSpec> = [("g".to_string(), group(None))].into();
        let weights = resolve_weights(&comparisons, &groups).unwrap();
        assert!((weights["g"] - 100.0 / 3.0).abs() < 1e-9);
        assert!((weights["a"] - 100.0 / 3.0).abs() < 1e-9);

        // A declared group weight participates in the total like any
        // comparison's: 70 + 20 + 20 = 110 is refused, naming the total.
        let comparisons: BTreeMap<String, ComparisonSpec> = [
            ("a".to_string(), spec(Some(70.0))),
            ("b".to_string(), spec(Some(20.0))),
        ]
        .into();
        let groups: BTreeMap<String, ComparisonGroupSpec> =
            [("g".to_string(), group(Some(20.0)))].into();
        let err = resolve_weights(&comparisons, &groups).unwrap_err();
        assert!(err.to_string().contains("110"), "{err}");

        // A group left unweighted when others are declared is the same silent
        // drop the per-column rule exists to prevent.
        let comparisons: BTreeMap<String, ComparisonSpec> =
            [("a".to_string(), spec(Some(80.0)))].into();
        let groups: BTreeMap<String, ComparisonGroupSpec> = [("g".to_string(), group(None))].into();
        assert!(resolve_weights(&comparisons, &groups).is_err());
    }

    fn group_config(group_yaml: &str) -> Config {
        let yaml = format!(
            "{}\ncomparison_groups:\n{group_yaml}",
            include_str!("../../er-config/tests/fixtures/test.yaml")
        );
        er_config::load_config_str(&yaml).expect("the probe config parses")
    }

    #[test]
    fn a_group_compiles_to_a_pooled_comparison_and_a_blocking_rule() {
        let config = group_config(
            "  any_phone:\n    attributes: [phone_e164, mobile_phone]\n    levels: [exact]\n",
        );
        let compiled = compile(&config).expect("the group config compiles");
        let settings: serde_json::Value = serde_json::from_str(&compiled.model_json).unwrap();
        let comparisons = settings["comparisons"].as_array().unwrap();

        // The group is one comparison, named as declared, after the per-column
        // ones.
        let group = comparisons
            .iter()
            .find(|c| c["output_column_name"] == "any_phone")
            .expect("the pooled comparison exists");
        let levels = group["comparison_levels"].as_array().unwrap();
        // Null level, exact level, ELSE.
        assert_eq!(levels.len(), 3);
        assert_eq!(levels[0]["is_null_level"], true);
        assert_eq!(
            levels[0]["sql_condition"].as_str().unwrap(),
            "(\"phone_e164_l\" IS NULL AND \"mobile_phone_l\" IS NULL) OR \
             (\"phone_e164_r\" IS NULL AND \"mobile_phone_r\" IS NULL)"
        );
        assert_eq!(
            levels[1]["sql_condition"].as_str().unwrap(),
            "(\"phone_e164_l\" = \"phone_e164_r\" OR \"phone_e164_l\" = \"mobile_phone_r\" OR \
             \"mobile_phone_l\" = \"phone_e164_r\" OR \"mobile_phone_l\" = \"mobile_phone_r\")"
        );
        assert_eq!(levels[2]["sql_condition"].as_str().unwrap(), "ELSE");

        // And one blocking rule appended after the config's declared four, so a
        // cross-field agreement can generate the candidate, not only score it.
        let rules = settings["blocking_rules_to_generate_predictions"]
            .as_array()
            .unwrap();
        assert_eq!(rules.len(), 5);
        assert_eq!(
            rules[4]["blocking_rule"].as_str().unwrap(),
            "(l.phone_e164 = r.phone_e164 OR l.phone_e164 = r.mobile_phone OR \
             l.mobile_phone = r.phone_e164 OR l.mobile_phone = r.mobile_phone)"
        );
    }

    #[test]
    fn a_group_refuses_tf_fixed_column_tokens_and_singletons() {
        let err = compile(&group_config(
            "  any_phone:\n    attributes: [phone_e164, mobile_phone]\n    levels: [exact]\n    tf: true\n",
        ))
        .unwrap_err();
        assert!(
            matches!(err, CompileError::GroupTfUnsupported { .. }),
            "{err}"
        );

        let err = compile(&group_config(
            "  names:\n    attributes: [given_name, family_name]\n    levels: [variant_match]\n",
        ))
        .unwrap_err();
        assert!(
            matches!(err, CompileError::LevelNotGroupCapable { .. }),
            "{err}"
        );

        let err = compile(&group_config(
            "  alone:\n    attributes: [phone_e164]\n    levels: [exact]\n",
        ))
        .unwrap_err();
        assert!(matches!(err, CompileError::GroupTooSmall { .. }), "{err}");

        // A group named like a comparison would put two gamma columns under one
        // name.
        let err = compile(&group_config(
            "  phone_e164:\n    attributes: [phone_e164, mobile_phone]\n    levels: [exact]\n",
        ))
        .unwrap_err();
        assert!(
            matches!(err, CompileError::GroupNameCollision { .. }),
            "{err}"
        );
    }

    #[test]
    fn a_config_without_groups_compiles_byte_identically() {
        // The hash-stability rule's compile-side half: no block declared, no
        // trace in the model.
        let plain = compile(
            &er_config::load_config_str(include_str!("../../er-config/tests/fixtures/test.yaml"))
                .unwrap(),
        )
        .unwrap();
        assert!(!plain.model_json.contains("any_phone"));
        let settings: serde_json::Value = serde_json::from_str(&plain.model_json).unwrap();
        assert_eq!(
            settings["blocking_rules_to_generate_predictions"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
    }

    #[test]
    fn a_compiled_model_records_the_comparator_algorithm_version() {
        // The stamp is what lets a reader tell which implementation built the
        // model once a comparator's SQL has changed underneath old models.
        let compiled = compile(
            &er_config::load_config_str(include_str!("../../er-config/tests/fixtures/test.yaml"))
                .unwrap(),
        )
        .unwrap();
        let settings = SettingsJson::from_json_str(&compiled.model_json).unwrap();
        assert_eq!(
            settings.comparator_algorithm_version,
            Some(COMPARATOR_ALGORITHM_VERSION)
        );
    }

    #[test]
    fn the_null_policy_decides_what_a_blank_means() {
        let base = ComparisonSpec {
            levels: vec![Some("exact".to_string())],
            tf: false,
            weight: None,
            null_policy: NullPolicy::Never,
        };
        // Default: a missing value is a null level — no evidence either way.
        let c = compile_comparison(
            "email",
            &base,
            100.0,
            &CompileOptions::default(),
            "name_variants",
        )
        .unwrap();
        let null_levels: Vec<_> = c
            .comparison_levels
            .iter()
            .filter(|l| l.is_null_level)
            .collect();
        assert_eq!(null_levels.len(), 1);
        assert_eq!(
            null_levels[0].sql_condition,
            "\"email_l\" IS NULL OR \"email_r\" IS NULL"
        );
        assert!(
            null_levels[0].m_probability.is_none(),
            "a null level carries no weight"
        );

        // Both-blank-matches: a positive level that must carry weight, placed
        // before the one-sided null level so it wins.
        let both = ComparisonSpec {
            null_policy: NullPolicy::BothBlankMatches,
            ..base.clone()
        };
        let c = compile_comparison(
            "email",
            &both,
            100.0,
            &CompileOptions::default(),
            "name_variants",
        )
        .unwrap();
        assert_eq!(
            c.comparison_levels[0].sql_condition,
            "\"email_l\" IS NULL AND \"email_r\" IS NULL"
        );
        assert!(c.comparison_levels[0].m_probability.is_some());
        assert!(!c.comparison_levels[0].is_null_level);
        assert!(
            c.comparison_levels[1].is_null_level,
            "one side blank still means no evidence"
        );
    }

    #[test]
    fn a_looser_level_is_worth_less_than_a_tighter_one() {
        let spec = ComparisonSpec {
            levels: vec![
                Some("exact".to_string()),
                Some("jaro_winkler:0.9".to_string()),
            ],
            tf: false,
            weight: None,
            null_policy: NullPolicy::Never,
        };
        let c = compile_comparison(
            "family_name",
            &spec,
            100.0,
            &CompileOptions::default(),
            "name_variants",
        )
        .unwrap();
        let bits =
            |l: &ComparisonLevelJson| (l.m_probability.unwrap() / l.u_probability.unwrap()).log2();
        // [null, exact, jaro, ELSE]
        assert!(
            bits(&c.comparison_levels[1]) > bits(&c.comparison_levels[2]),
            "exact must outweigh fuzzy"
        );
        assert!(
            bits(&c.comparison_levels[3]) < 0.0,
            "disagreement must count against the pair"
        );
    }

    #[test]
    fn tf_adjustment_lands_on_the_exact_level_only() {
        let spec = ComparisonSpec {
            levels: vec![
                Some("exact".to_string()),
                Some("jaro_winkler:0.9".to_string()),
            ],
            tf: true,
            weight: None,
            null_policy: NullPolicy::Never,
        };
        let c = compile_comparison(
            "family_name",
            &spec,
            100.0,
            &CompileOptions::default(),
            "name_variants",
        )
        .unwrap();
        let tf: Vec<_> = c
            .comparison_levels
            .iter()
            .filter(|l| l.tf_adjustment_column.is_some())
            .collect();
        assert_eq!(tf.len(), 1, "exactly one level carries the TF adjustment");
        assert_eq!(tf[0].sql_condition, "\"family_name_l\" = \"family_name_r\"");
    }
}
