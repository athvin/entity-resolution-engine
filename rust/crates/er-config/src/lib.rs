//! The S6 configuration document and its `config_hash` (port of
//! `src/er/config/{schema,hashing,loader}.py`, DesignDoc.md S6/S6.1/S5.2).
//!
//! `config_hash` (S5.2) is the SHA-256 of the validated, S6.1-normalized document
//! serialised as JSON with **sorted keys, compact `,`/`:` separators, UTF-8, no
//! ASCII escaping**. The ordering is why the port is byte-identical to Python
//! without reproducing field order: Python uses `json.dumps(sort_keys=True)`, and
//! here [`canonical_document`] routes through `serde_json::Value` whose object is a
//! `BTreeMap` (keys sorted) and whose `to_string` is already compact. The digest is
//! taken over the post-normalisation document, so two configs differing only by a
//! redundant `null` level or a missing terminal survivorship rule hash identically.
//!
//! Every block is `deny_unknown_fields` — the S6 `extra='forbid'` rule: a key the
//! spec does not name is a typo, and a typo that validates is a tunable silently
//! taking its default. The cross-field validators V1–V16 are not yet ported; this
//! crate parses, normalises, and hashes (the S5.2 contract).

use std::collections::BTreeMap;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod dictionaries;
pub use dictionaries::{DictionaryMode, ReplacementDictionaries};

/// S6.1 appends this as the terminal element of every survivorship chain, making
/// each chain a total order over an entity's records.
pub const TERMINAL_SURVIVORSHIP_RULE: &str = "record_key ASC";

/// Source names beginning with this prefix are reserved for engine-synthesized
/// sources and rejected in a user document (S6.1 V11).
pub const RESERVED_SOURCE_PREFIX: &str = "_";

/// Group tokens are interpolated into generated SQL identifiers such as
/// `attr_<token>` and `_token_composite`. A safe fragment starts with an ASCII
/// letter or underscore and continues with ASCII letters, digits, or underscores.
#[must_use]
pub fn is_sql_identifier_fragment(token: &str) -> bool {
    let mut bytes = token.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The top-level blocks of S6, in document order — the count is the array's own
/// length, deliberately not restated in prose (it has read "fourteen" since it
/// held sixteen). [`Config`]'s S6 block fields MUST equal this set; the `entity_type` discriminator (added for the
/// Account entity type) is a meta-field, not an S6 block, and is excluded.
pub const CONFIG_BLOCKS: [&str; 22] = [
    "tenant",
    "thresholds",
    "models",
    "standardization",
    "transforms",
    "replacement_dictionaries",
    "sources",
    "features",
    "blocking",
    "constraints",
    "comparisons",
    "comparison_groups",
    "segments",
    "data_quality",
    "survivorship",
    "training",
    "storage",
    "versions",
    "generator",
    "clustering",
    "coherence",
    "correction_pass",
];

/// S6 `transforms`: ordered cleanse rules per canonical attribute, applied to
/// the raw value BEFORE standardization.
///
/// Before standardization, not after, and that ordering is the point: the
/// normalizers decide what an email or a phone number IS, and feeding them
/// `"  BOB@EXAMPLE.COM "` or `"(415) 555-0100"` wastes their judgement on
/// noise a cleanse rule removes for free. A rule that ran afterwards would be
/// editing the engine's conclusion instead of its input.
///
/// Every rule is a pure scalar expression over one column, so the whole chain
/// compiles into the staging projection and costs nothing extra to run. Ops
/// that need two columns (concat) are deliberately absent for now rather than
/// half-present: they change the projection's shape, not just a value.
///
/// Absent from the canonical document when empty, so `config_hash` — and every
/// `std_hashes` golden — is unchanged for a config with no rules. A config that
/// DOES declare rules changes the standardized corpus, which moves
/// `config_hash` and so promotes the next incremental run to a full one through
/// the existing drift guard. That is correct: the corpus was standardized
/// differently.
pub type Transforms = BTreeMap<String, Vec<TransformRule>>;

/// One cleanse operation. `op` is the discriminator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransformRule {
    /// Lowercase.
    Lower,
    /// Uppercase.
    Upper,
    /// Strip leading and trailing whitespace.
    Trim,
    /// Literal substring replacement.
    Replace { from: String, to: String },
    /// Regular-expression replacement, every occurrence.
    RegexReplace {
        pattern: String,
        #[serde(default)]
        replacement: String,
    },
    /// Remove every one of these characters. A chain of literal replacements
    /// rather than a character class, so there is no escaping to get wrong and
    /// `-` or `]` behave like any other character.
    Strip { chars: String },
    /// 1-based substring.
    Substring { start: i64, length: i64 },
    /// Replace an empty or missing value with a constant. Trims first, so a
    /// whitespace-only cell counts as missing.
    Default { value: String },
    /// Map exact values to replacements; anything unmatched passes through.
    Dictionary { map: BTreeMap<String, String> },
    /// Reuse a directed mapping from this configuration's named registry.
    NamedDictionary {
        dictionary: String,
        #[serde(default, skip_serializing_if = "DictionaryMode::is_value")]
        mode: DictionaryMode,
    },
    /// Remove whole tokens named by a seeded ignore-words dictionary — the
    /// spec's second dictionary type, the stop-words list. Tokens match
    /// case-insensitively and leave verbatim otherwise:
    /// `{op: ignore_words, dictionary: legal_suffixes}` turns "Acme Inc" into
    /// "Acme" when the org's dictionary carries `inc`. The dictionary rows
    /// are seeded per run like the nickname lexicon; the rendered SQL reads
    /// them through the session-local [`IGNORE_WORDS_MACRO`] rather than
    /// inlining tenant data into the projection.
    IgnoreWords { dictionary: String },
}

/// The temp relation `er_cli::seed_ignore_words` fills per run —
/// `(word, dictionary, active)` rows, the inspectable record of the seeded
/// dictionaries, exactly as `nickname_variants` is for
/// `er_cli::seed_lexicon`. The transform's rendered SQL reads the
/// [`IGNORE_WORDS_MACRO`] view of the same rows, not this relation.
pub const IGNORE_WORDS_RELATION: &str = "ignore_words";

/// The temp macro an `ignore_words` transform's rendered SQL actually calls,
/// seeded by `er_cli::seed_ignore_words` from the same rows that fill
/// [`IGNORE_WORDS_RELATION`]: `er_ignore_words()` returns a flat `varchar[]`
/// literal of `dictionary ‖ chr(31) ‖ word` entries. The lookup goes through
/// a literal-bearing macro because DuckDB's binder rejects subqueries inside
/// lambda expressions, which rules out the lexicon's correlated-subquery
/// shape. chr(31) is the unit separator the dictionary hash already uses —
/// the write path refuses control characters in words and dictionary names,
/// so the encoding cannot collide.
pub const IGNORE_WORDS_MACRO: &str = "er_ignore_words";

impl TransformRule {
    /// Resolve named mappings from the same versioned configuration as the rule.
    #[must_use]
    pub fn apply_sql_with_dictionaries(
        &self,
        expr: &str,
        dictionaries: &ReplacementDictionaries,
    ) -> String {
        if let Self::NamedDictionary { dictionary, mode } = self {
            return dictionaries::render(dictionaries.get(dictionary), *mode, expr);
        }
        self.apply_sql(expr)
    }

    /// Wrap `expr` in this rule, returning a scalar SQL expression.
    ///
    /// String literals are escaped by doubling quotes — these values come from a
    /// tenant's config, which is authored by an admin but is still input.
    #[must_use]
    pub fn apply_sql(&self, expr: &str) -> String {
        let lit = |v: &str| format!("'{}'", v.replace('\'', "''"));
        match self {
            Self::NamedDictionary { .. } => {
                "error('a named dictionary must be resolved from its configuration')".into()
            }
            Self::Lower => format!("lower({expr})"),
            Self::Upper => format!("upper({expr})"),
            Self::Trim => format!("trim({expr})"),
            Self::Replace { from, to } => {
                format!("replace({expr}, {}, {})", lit(from), lit(to))
            }
            Self::RegexReplace {
                pattern,
                replacement,
            } => format!(
                "regexp_replace({expr}, {}, {}, 'g')",
                lit(pattern),
                lit(replacement)
            ),
            Self::Strip { chars } => chars.chars().fold(expr.to_string(), |acc, c| {
                format!("replace({acc}, {}, '')", lit(&c.to_string()))
            }),
            Self::Substring { start, length } => {
                format!("substr({expr}, {start}, {length})")
            }
            Self::Default { value } => {
                format!("coalesce(nullif(trim({expr}), ''), {})", lit(value))
            }
            Self::Dictionary { map } => {
                let mut arms = String::new();
                for (from, to) in map {
                    use std::fmt::Write as _;
                    let _ = write!(arms, " when {} then {}", lit(from), lit(to));
                }
                // `else` passes the value through: a dictionary is a correction
                // list, not an allowlist, and nulling the unmatched values would
                // silently delete most of a column.
                format!("case {expr}{arms} else {expr} end")
            }
            Self::IgnoreWords { dictionary } => {
                // Split on whitespace, drop the tokens the dictionary names
                // (case-insensitively, so `Inc` matches a stored `inc`), and
                // rejoin VERBATIM — removal is this rule's whole job; changing
                // the survivors' case or spelling is `lower`'s or `replace`'s.
                // Every step propagates NULL, so a missing value stays missing
                // rather than becoming "" and tripping a later `default` rule.
                // `lambda w:` is the current DuckDB lambda syntax; the `->`
                // arrow is deprecated and goes away.
                format!(
                    "array_to_string(list_filter(string_split({expr}, ' '), lambda w: \
                     not list_contains({IGNORE_WORDS_MACRO}(), {} || chr(31) || lower(w))), ' ')",
                    lit(dictionary)
                )
            }
        }
    }
}

/// The canonical attributes the S4.2 standardization macros consume; every
/// `sources.<name>.columns` mapping must cover all of them (V11).
pub const CANONICAL_ATTRIBUTES: [&str; 9] = [
    "given_name",
    "family_name",
    "email",
    "phone",
    "address_line",
    "addr_city",
    "addr_region",
    "addr_postal",
    "birth_date",
];

/// The entity type a tenant's config resolves. `Person` is the default and the
/// only type the existing pipeline standardizes/matches today; `Account` selects
/// the parallel Account attribute set + schema (the standardize/match/frontend
/// paths land in later sub-PRs). A meta-discriminator, NOT one of the S6
/// [`CONFIG_BLOCKS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityType {
    #[default]
    Person,
    Account,
}

impl EntityType {
    /// Whether this is the default `Person` type. Used by [`Config`]'s
    /// `skip_serializing_if` so a person config serialises byte-identically to a
    /// pre-`entity_type` document — `config_hash` is unchanged for every existing
    /// (person) tenant.
    #[must_use]
    pub fn is_person(&self) -> bool {
        matches!(self, EntityType::Person)
    }
}

/// The canonical attributes for the Account/Org entity type (the `Account`
/// analogue of [`CANONICAL_ATTRIBUTES`]); every `sources.<name>.columns` mapping
/// for an Account config must cover all of them.
pub const ACCOUNT_CANONICAL_ATTRIBUTES: [&str; 7] = [
    "company_name",
    "domain",
    "phone",
    "addr_street",
    "addr_city",
    "addr_region",
    "addr_postal",
];

/// The canonical attribute set for an entity type: the person nine or the
/// Account seven. The source-mapping coverage contract (V11) is enforced against
/// whichever set this returns.
#[must_use]
pub fn canonical_attributes(entity_type: EntityType) -> &'static [&'static str] {
    match entity_type {
        EntityType::Person => &CANONICAL_ATTRIBUTES,
        EntityType::Account => &ACCOUNT_CANONICAL_ATTRIBUTES,
    }
}

/// S6 `thresholds` (units + gray band are normative in S4.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thresholds {
    pub auto_merge: f64,
    pub review_low: f64,
    /// How much evidence a field at full agreement contributes, in bits of log2
    /// Bayes factor, when an untrained model is compiled from this config.
    /// Absent means `er-compile`'s global default.
    ///
    /// **Why it belongs beside the thresholds rather than in a block of its
    /// own.** A threshold is meaningless without the scale it is measured on:
    /// `auto_merge: 20` means "most of the evidence" at a 22-bit scale and
    /// "a third of it" at 60. The two numbers have to be read together, and
    /// `er_cli::TrainReport::scale_divergence` exists precisely because they can
    /// drift apart — a config published before training carries the assumed
    /// scale, a model trained afterwards carries the measured one.
    ///
    /// **Why it is optional, and must stay so.** `er-compile`'s default was
    /// calibrated on the committed PERSON reference model, which measures 59.9
    /// bits; the committed ACCOUNT model measures 21.8, and compiled with the
    /// same 60. Until now there was no way for a tenant to say so: the
    /// `compile_with` seam existed with no production caller, so the constant
    /// was global in practice however corpus-dependent its own doc comment said
    /// it was. `er train` reports what a corpus actually supports
    /// (`TrainReport::full_agreement_bits`); this is where that measurement can
    /// be acted on.
    ///
    /// `skip_serializing_if` is load-bearing, for the reason `entity_type`,
    /// `approval` and `models` each carry it: the canonical document feeds
    /// `config_hash`, so an absent value must serialise to nothing and leave
    /// every existing tenant's hash — and therefore every committed golden —
    /// byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_agreement_bits: Option<f64>,
    /// What a disagreement costs, as a fraction of what an agreement earns.
    /// Absent means `er-compile`'s global default. Same hash-stability rule as
    /// [`Thresholds::full_agreement_bits`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disagreement_ratio: Option<f64>,
}

/// How a member's edges combine with the members before it (E5b-2d).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineMode {
    /// Score every candidate pair; the edges union with every other member's.
    /// The default, and what every member meant before this field existed.
    #[default]
    AndRun,
    /// Score only the pairs no EARLIER member has already matched.
    ///
    /// Purely a cost lever, and that is worth stating because it reads like a
    /// semantic one: the edge set is IDENTICAL either way — a pair this member
    /// matches that an earlier one already matched adds nothing to a union, and
    /// that holds with per-member thresholds too. What changes is how many
    /// pairs reach the scoring stage, which is the expensive half.
    ThenRun,
}

impl CombineMode {
    /// Whether this is the default, for `skip_serializing_if`.
    #[must_use]
    pub fn is_default(&self) -> bool {
        matches!(self, Self::AndRun)
    }
}

/// One member of the matching ensemble (E5b): a registry model name, the
/// threshold its own edges auto-merge at, and how it combines with the members
/// before it.
///
/// The name refers to a `matching_models` row's `name`, whose ACTIVE version is
/// what a run scores with — so retraining a member is an activate in the
/// registry, not a config publish. That is also why activation had to become
/// unique per `(org, name)` rather than per org (E5b-1): several members are
/// active at once by definition.
///
/// Members UNION at the corpus threshold: each scores the whole candidate set,
/// and a pair merges if any member put it at or above `thresholds.auto_merge`.
/// That is what the existing model-blind edge read already computes, which is
/// why this slice needs no new SQL and no change to reconcile.
///
/// Deliberately absent, each landing with the code that reads it rather than
/// before it — a declared field nothing honours is the dead-config shape this
/// program has already found once:
///
/// * a per-member `threshold`. It needs the resolved `model_version ->
///   threshold` mapping available wherever clustering happens, and that mapping
///   lives in the registry (Postgres) while `run_correct` re-clusters from the
///   lake alone. Persisting the resolved ensemble on the run row is the fix, and
///   it is DDL.
/// * a `mode` (`and_run` / `then_run`). The cascade is a predicate on which
///   pairs a later member scores at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSpec {
    /// The registry name whose active version this member scores with.
    pub name: String,
    /// The probability this member's edges must clear to auto-merge (E5b-2c).
    ///
    /// Absent means `thresholds.auto_merge` — the corpus-wide number — which is
    /// what every member meant before this field existed, so an existing config
    /// hashes byte-identically and clusters identically.
    ///
    /// Per MEMBER rather than per corpus because an ensemble's whole point is
    /// that its members disagree: a strict model built for precision and a
    /// loose one built for recall cannot share one number without one of them
    /// being wrong. E5b-2 wrote this field and then REMOVED it rather than ship
    /// it inert, because the resolved mapping had nowhere to live that
    /// `run_correct` could reach; it is back now that the run row carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    /// How this member's edges combine with the members before it (E5b-2d).
    ///
    /// `and_run` is the default and is omitted from the canonical document, so
    /// an existing config hashes byte-identically. Order is the document's:
    /// `then_run` means "after the members declared above me", which is why
    /// `models:` is a list rather than a map.
    #[serde(default, skip_serializing_if = "CombineMode::is_default")]
    pub mode: CombineMode,
}

/// S6 `standardization`, consumed by `email_norm` / `phone_e164`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standardization {
    pub email_strip_plus_addressing: bool,
    pub email_placeholders: Vec<String>,
    pub phone_default_region: String,
}

/// S6 `sources.<name>`: one delivering system and its column mapping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    pub adapter: String,
    pub priority_rank: i64,
    pub record_id_column: String,
    pub updated_at_column: String,
    pub date_format: String,
    /// canonical attribute -> the column that carries it in this source, in
    /// YAML-declared order. The order is load-bearing: ingest's `content_hash`
    /// (S4.1) hashes `columns.values()` in exactly this order, so it is an
    /// `IndexMap`, not a sorted map. (`config_hash` re-sorts it, so the digest is
    /// order-independent — only the ingest preimage is not.)
    pub columns: IndexMap<String, String>,
}

/// S6 `blocking[]`: one candidate-generation key and the expression that builds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockingRule {
    pub key_type: String,
    pub expr: String,
}

/// What a missing value means for one comparison.
///
/// The default is deliberately NOT the competitor's. DataGroomr defaults to
/// "match if both blank", which its own users hit as a false-positive trap: a
/// thousand records with no phone number are not a thousand copies of one
/// person. Here a blank is *no evidence* — the pair is scored on its other
/// fields — and a tenant that wants the other behaviour asks for it by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NullPolicy {
    /// A missing value on either side contributes nothing (the engine's
    /// `NullLevel`: gamma -1, excluded from the score).
    #[default]
    Never,
    /// Two blanks are treated as agreement and carry weight.
    BothBlankMatches,
    /// A blank on either side is treated as agreement. Rarely what anyone
    /// wants; offered because migrating an existing rule set sometimes needs it.
    EitherBlankMatches,
}

/// S6 `constraints`: hard rules about which pairs may be considered at all,
/// applied BEFORE any similarity is scored.
///
/// These are not weights. A weight says "this field matters more"; a constraint
/// says "without this, do not even look". That distinction is the whole point:
/// a probabilistic score can always be outvoted by enough weak agreement, which
/// is how a matcher merges two different people who happen to share a city and
/// a first name. A constraint cannot be outvoted.
///
/// All three compile to conjuncts on every blocking rule, so a pair that
/// violates one is never generated as a candidate — the cheapest possible place
/// to enforce it, and the only place where "before similarity counts" is
/// literally true.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchConstraints {
    /// Columns that must be EQUAL and NON-BLANK for a pair to be a candidate.
    /// The matrix's "required match" / "must-match key": a tax id or account
    /// number that has to agree before similarity means anything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_match: Vec<String>,
    /// Columns that VETO a pair when both sides are present and they differ.
    /// Different from `required_match`: a missing value is tolerated (plenty of
    /// records have no SSN), but two different non-null values are proof these
    /// are different people. This is what prevents the catastrophic false merge
    /// on a strong identifier.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub veto: Vec<String>,
    /// Columns whose EQUALITY excludes a pair — the relationship exclusion.
    /// Records sharing a household, a parent account or a joint-account id are
    /// related, not duplicates, and they are the classic false positive in
    /// person resolution: two people at one address with one surname.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_when_equal: Vec<String>,
    /// The multi-level form of the relationship exclusion (spec 1.25): records
    /// on one ANCESTOR CHAIN of a declared hierarchy are related, not
    /// duplicates — and unlike `exclude_when_equal` on the parent column, which
    /// only sees one level, this walks the chain, so a grandparent and a
    /// grandchild are excluded too while siblings (who share a parent but sit
    /// on no chain together) still group. Declaring the block turns the
    /// exclusion ON; `include_parent_child: true` is the explicit opt-out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_hierarchy: Option<HierarchyExclusion>,
}

/// One declared record hierarchy: which raw source column carries the parent
/// reference, and whether ancestor-chain pairs are admitted anyway.
///
/// `parent` names a key of the standardized record's `metadata` — the JSON of
/// every source column NOT mapped to a canonical attribute — because a parent
/// reference (Salesforce's `ParentId`, a household id pointing at a record) is
/// raw linkage, not a matchable attribute. Its value must equal the parent
/// record's own source record id within the same source system; a key absent
/// from the data builds no chain and excludes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HierarchyExclusion {
    /// The metadata key holding the parent record's source id, e.g. `ParentId`.
    pub parent: String,
    /// The spec's "Include Parent/Child" toggle: `true` keeps the hierarchy
    /// declared but admits ancestor-chain pairs as candidates again. The
    /// DEFAULT is exclusion — declaring a hierarchy is turning it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_parent_child: bool,
}

impl MatchConstraints {
    /// Whether anything is declared. An empty block compiles to no conjuncts at
    /// all, which is what keeps an existing config's model byte-identical.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.required_match.is_empty()
            && self.veto.is_empty()
            && self.exclude_when_equal.is_empty()
            && self.exclude_hierarchy.is_none()
    }

    /// Every column the block names, for validating them against the schema.
    /// `exclude_hierarchy.parent` is deliberately NOT here: it names a
    /// `metadata` key (a raw source column), not a standardized column, so the
    /// schema check cannot vouch for it.
    pub fn columns(&self) -> impl Iterator<Item = &str> {
        self.required_match
            .iter()
            .chain(&self.veto)
            .chain(&self.exclude_when_equal)
            .map(String::as_str)
    }
}

/// S6 `comparisons.<column>`: the comparison levels and whether TF adjustment applies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonSpec {
    /// A YAML `null` token is the explicit `NullLevel`; S6.1 normalization removes
    /// it (the comparison builder always emits `NullLevel` first regardless).
    pub levels: Vec<Option<String>>,
    #[serde(default)]
    pub tf: bool,
    /// This field's share of the score, 0..=100. When any comparison declares a
    /// weight they all must, and they must total 100 — a silently-defaulted
    /// weight would drop a field out of the model. When none declares one, the
    /// comparisons share the score equally.
    ///
    /// `skip_serializing_if` is load-bearing: the canonical document feeds
    /// `config_hash`, so an absent weight must not serialize, or every existing
    /// tenant config would change hash and trigger a rebuild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    /// What a blank means here. Omitted from the canonical document when it is
    /// the default, for the same hash-stability reason as `weight`.
    #[serde(default, skip_serializing_if = "is_default_null_policy")]
    pub null_policy: NullPolicy,
}

/// `skip_serializing_if` predicate for [`ComparisonSpec::null_policy`].
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_default_null_policy(policy: &NullPolicy) -> bool {
    *policy == NullPolicy::Never
}

/// S6 `comparison_groups.<name>`: a set of attributes compared as a POOL rather
/// than pairwise by name (spec unit 1.9, E5).
///
/// The case it exists for: a CRM holds one phone in `mobile` and the same
/// phone in `home_phone` constantly, and same-column comparison scores that
/// pair as disagreement on two fields — worse than no evidence, because it
/// pushes a true duplicate below threshold. In a group, any member on the left
/// compares against every member on the right, so the cross-field agreement is
/// seen as agreement.
///
/// A group compiles to ONE pooled comparison (each declared level OR'd over
/// the attribute cross-product) plus one blocking rule, so a cross-field
/// agreement can generate the candidate as well as score it. `tf` is refused:
/// a pool has no single frequency distribution, and attaching one member's
/// term frequencies would mis-weight the others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonGroupSpec {
    /// The attributes in the pool. At least two — a one-attribute group is a
    /// comparison — and each must name a standardized column (checked at
    /// publish).
    pub attributes: Vec<String>,
    /// The comparison levels, as on [`ComparisonSpec`]. `variant_match` and
    /// `address_components` are refused here: both are bound to fixed columns
    /// (the lexicon's `name_variants`, the schema's `addr_*`) and have no
    /// pairwise reading.
    pub levels: Vec<Option<String>>,
    /// Refused at compile time — see the struct doc. Declared so a config that
    /// sets it fails loudly rather than silently ignoring it.
    #[serde(default)]
    pub tf: bool,
    /// This group's share of the score, 0..=100, counted alongside the
    /// per-column comparisons: when any comparison or group declares a weight
    /// they all must, and the union must total 100.
    ///
    /// `skip_serializing_if` is load-bearing for the same reason as
    /// [`ComparisonSpec::weight`]: the canonical document feeds `config_hash`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    /// What an all-blank pool means. `Never` (the default): a side whose
    /// members are all missing offers no evidence. `BothBlankMatches`: both
    /// sides entirely blank counts as agreement. `EitherBlankMatches`: either
    /// side entirely blank counts as agreement.
    #[serde(default, skip_serializing_if = "is_default_null_policy")]
    pub null_policy: NullPolicy,
}

/// S6 `training.em`: the arguments of every EM session (S4.3.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingEm {
    pub fix_u_probabilities: bool,
    #[serde(default)]
    pub max_pairs: Option<i64>,
}

/// S6 `training`. Every argument of the S4.3.2 call sequence comes from here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Training {
    pub deterministic_rules: Vec<String>,
    pub recall: f64,
    pub u_max_pairs: i64,
    /// REQUIRED with no default (V10).
    ///
    /// **Currently inert, and the reason it is required is not the reason this
    /// comment used to give.** It said "a defaulted seed makes the training
    /// determinism test's byte-equality claim unreproducible", which asserts a
    /// causal role the field does not have: `dedupe_core::linker` builds
    /// `UOptions { max_pairs: cfg.u_max_pairs, ..Default::default() }`, whose
    /// `seed` is `None`, so this value never reaches the sampler. Determinism
    /// does hold — `estimate_u` samples on `hash(<uid>) % 1e9`, which is
    /// reproducible with or without a salt — it simply does not come from here.
    /// Changing this number in a tenant config produces a byte-identical model.
    ///
    /// Wiring it is a deliberate behaviour change (every tenant's u-sample, and
    /// therefore every committed golden, would move), so it is left as-is rather
    /// than quietly connected.
    pub u_seed: i64,
    /// Inert: see [`Training::u_seed`]. The sampler's method is not selectable —
    /// `estimate_u` always uses the deterministic hash bucket.
    #[serde(default = "default_sampling_method")]
    pub u_sampling_method: String,
    /// Inert: see [`Training::u_seed`]. `UOptions::default()` supplies
    /// `Some(100)` and this is never read, so the effective minimum is always
    /// 100 observations per level. `er_server::config_check` reads the default
    /// rather than this field for exactly that reason.
    #[serde(default)]
    pub u_min_count_per_level: Option<i64>,
    /// Inert: see [`Training::u_seed`]. The sampler always uses
    /// `UOptions::default()`'s 10 chunks.
    #[serde(default = "default_num_chunks")]
    pub u_num_chunks: i64,
    pub em_blocking_rules: Vec<String>,
    pub em: TrainingEm,
}

fn default_sampling_method() -> String {
    "bernoulli".to_string()
}

fn default_num_chunks() -> i64 {
    10
}

/// S6 `storage`: where the lake, the drop folder and the model artifacts live.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    pub data_path: String,
    pub drop_dir: String,
    pub model_uri_prefix: String,
}

/// S6 `versions`: the version strings the stages stamp into their output rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Versions {
    pub std_version: String,
    pub survivorship_version: String,
    pub address_parser_version: String,
}

/// S6 `generator`: the seed of the synthetic-data generator (S8, S10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Generator {
    pub seed: i64,
}

/// S6 `clustering`: the label-propagation bounds (S4.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clustering {
    pub max_iterations: i64,
    pub cut_protect_probability: f64,
}

/// S6 `coherence`: the phase-2 embedding scorer; `noop` in v1 (S11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coherence {
    pub scorer: String,
}

/// S6 `correction_pass`: when the periodic full-corpus correction runs (S4.7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectionPass {
    pub cadence: String,
}

/// S6 `segments`: named slices of the corpus, `name -> SQL predicate` over the
/// standardized columns (e.g. `west: "addr_region in ('CA','OR','WA')"`).
///
/// A segment bounds how much work ONE run does, not what it is allowed to see.
/// The scoped pass scores the segment against the **whole** corpus — segment ×
/// everything, plus segment × segment — and reuses the stored scores for pairs
/// where neither endpoint is in the segment. With the model and the TF snapshot
/// frozen those stored numbers are exactly what a re-score would produce, so a
/// scoped run leaves `match_scores` in the state a full run would, and running
/// each segment in turn covers the corpus with no pair left unscored. That is
/// the one thing an operator actually needs from "split your dataset", and the
/// obvious reading — filter the corpus down to the segment and resolve that —
/// cannot give it, because every cross-segment duplicate would be invisible and
/// records outside the slice would lose the entities they are already in.
///
/// The predicate is declared in config and referenced **by name** at run time,
/// never supplied with the request: a job carrying raw SQL would be an injection
/// surface, and a name can be checked against the published config. Every
/// predicate is parsed and column-checked at publish, like a blocking rule.
pub type Segments = BTreeMap<String, String>;

/// S6 `data_quality`: how a per-record quality score is computed.
///
/// Three dimensions, because they fail independently and a single number that
/// mixes them tells an operator nothing about what to fix: a record can be
/// COMPLETE and wrong (a malformed email in every field), VALID and empty (one
/// good email and nothing else), or both and five years out of date.
///
/// Each dimension is scored only where it APPLIES. A record with no email is
/// already penalised for that by completeness; scoring its validity as zero as
/// well would penalise the same absence twice and make "fill in the blanks"
/// look like it fixes validity. So validity is measured over the validatable
/// fields that are PRESENT, and a record with none of them is scored on the
/// other dimensions alone rather than being given a zero it did not earn.
///
/// Absent from the canonical document when unset, so `config_hash` is unchanged
/// for every config written before quality scoring existed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataQuality {
    /// Attributes that count toward completeness, with their weights. A field
    /// nobody uses should not drag a record's score down, so this is declared
    /// rather than "every column".
    pub completeness: BTreeMap<String, f64>,
    /// Relative weight of each dimension in the final score.
    #[serde(default = "default_dq_weights")]
    pub weights: DataQualityWeights,
    /// A record whose source timestamp is this recent scores full marks for
    /// freshness.
    #[serde(default = "default_fresh_days")]
    pub fresh_days: i64,
    /// A record this old scores zero for freshness; in between it decays
    /// linearly. Must exceed `fresh_days`.
    #[serde(default = "default_stale_days")]
    pub stale_days: i64,
}

/// How much each dimension contributes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataQualityWeights {
    pub completeness: f64,
    pub validity: f64,
    pub freshness: f64,
}

fn default_dq_weights() -> DataQualityWeights {
    DataQualityWeights {
        completeness: 1.0,
        validity: 1.0,
        freshness: 1.0,
    }
}

const fn default_fresh_days() -> i64 {
    90
}

const fn default_stale_days() -> i64 {
    1095
}

impl DataQuality {
    /// Whether scoring is configured at all. Used by `skip_serializing_if` so an
    /// unset block leaves `config_hash` untouched.
    #[must_use]
    pub fn is_unset(&self) -> bool {
        self.completeness.is_empty()
    }
}

impl Default for DataQuality {
    fn default() -> Self {
        Self {
            completeness: BTreeMap::new(),
            weights: default_dq_weights(),
            fresh_days: default_fresh_days(),
            stale_days: default_stale_days(),
        }
    }
}

/// One set of fields that survive together from a single member record (1.6c).
///
/// The decision is made once for the whole group and every field in it is taken
/// from the winning record, which is what keeps a composite value internally
/// consistent. `address` is the long-standing instance of this shape; the block
/// exists so a tenant can declare others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurvivorshipGroup {
    /// The standardized columns that travel together. Must name real columns
    /// for the config's `entity_type`, and no column may appear in two groups —
    /// both refused at publish rather than discovered in a golden assembly.
    pub fields: Vec<String>,
    /// The field whose value the survivorship chain ranks on.
    ///
    /// Absent means rank on the CONCATENATION of every field in the group,
    /// which is what `address` has always done: `most_common` over the whole
    /// address picks the most common address, not the most common street. Name
    /// one when the group has a natural key — rank a name pair on
    /// `family_name`, or a postal address on `addr_postal` — and the other
    /// fields follow the record that won.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controlling: Option<String>,
}

/// What happens to a run's review queue after the run (#1613).
///
/// A block of its own rather than a field of [`Thresholds`]: the thresholds
/// decide which pairs reach the queue, this decides who may answer them. Today
/// it holds only the AI policy; the block is where the next queue policy goes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPolicy {
    #[serde(default)]
    pub ai: AiReviewPolicy,
}

impl ReviewPolicy {
    /// Whether nothing differs from the default, for `skip_serializing_if`.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Whether a model may answer the dataset's grey-zone pairs, and how far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiReviewMode {
    /// No model sees the queue unattended. The default, and what every config
    /// written before the policy existed means.
    #[default]
    Off,
    /// The model's recommendation is recorded on each pair; a person decides.
    Recommend,
    /// A `match` or `no_match` at or above `min_confidence` is resolved, as a
    /// steward's resolution would be, under the model's name. Everything else
    /// stays in the queue with the recommendation attached.
    Decide,
}

impl AiReviewMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Recommend => "recommend",
            Self::Decide => "decide",
        }
    }
}

/// The confidence `decide` acts at when the document names none.
pub const DEFAULT_AI_MIN_CONFIDENCE: f64 = 0.9;

/// How many pairs one run may send to the model when the document names no
/// cap. A cost guard first: every pair is one paid call.
pub const DEFAULT_AI_MAX_DECISIONS_PER_RUN: u32 = 200;

/// The largest per-run cap a document may set. One run's pairs are judged by
/// one task attempt; past this the attempt's runtime, not the bill, is the
/// constraint, and the remainder is simply picked up by the next run.
pub const MAX_AI_DECISIONS_PER_RUN: u32 = 2_000;

fn default_ai_min_confidence() -> f64 {
    DEFAULT_AI_MIN_CONFIDENCE
}

fn default_ai_max_decisions_per_run() -> u32 {
    DEFAULT_AI_MAX_DECISIONS_PER_RUN
}

/// `review.ai`: the dataset's policy for unattended AI review (#1613).
///
/// The org's AI switch outranks it: with AI off for the org, `decide` does
/// nothing. The policy only narrows what the switch allows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiReviewPolicy {
    #[serde(default)]
    pub mode: AiReviewMode,
    /// The model's own confidence (0–1) a `decide` verdict must reach to be
    /// acted on. Not the matcher's probability: the pair is in the grey band
    /// precisely because that one is undecided.
    #[serde(default = "default_ai_min_confidence")]
    pub min_confidence: f64,
    /// How many pairs one run sends to the model. Every pair is one call, so
    /// this caps the run's cost and its decisions both; the pairs past it stay
    /// in the queue and the next run starts where this one stopped.
    #[serde(default = "default_ai_max_decisions_per_run")]
    pub max_decisions_per_run: u32,
}

impl Default for AiReviewPolicy {
    fn default() -> Self {
        Self {
            mode: AiReviewMode::Off,
            min_confidence: DEFAULT_AI_MIN_CONFIDENCE,
            max_decisions_per_run: DEFAULT_AI_MAX_DECISIONS_PER_RUN,
        }
    }
}

impl AiReviewPolicy {
    /// Whether a run's queue is sent to the model at all.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.mode != AiReviewMode::Off
    }

    /// Why the policy is not usable, or `None` when it is.
    fn invalid(&self) -> Option<String> {
        if !(0.0..=1.0).contains(&self.min_confidence) {
            return Some(format!(
                "review.ai.min_confidence must be between 0 and 1, not {}",
                self.min_confidence
            ));
        }
        if !(1..=MAX_AI_DECISIONS_PER_RUN).contains(&self.max_decisions_per_run) {
            return Some(format!(
                "review.ai.max_decisions_per_run must be between 1 and {MAX_AI_DECISIONS_PER_RUN}, \
                 not {}",
                self.max_decisions_per_run
            ));
        }
        None
    }
}

/// Which tag gates an automated merge (O5c).
///
/// Empty means no scheduled job ever merges on a tenant's behalf, and that is
/// the default: an approval workflow that is on until switched off would merge
/// groups nobody looked at.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// The tag name a steward applies to a review group to approve its merge.
    ///
    /// A NAME, resolved against the tenant's own vocabulary at run time, rather
    /// than a tag id: a config is a document a human edits and copies between
    /// environments (O9), and an id would not survive the copy. Resolving by
    /// name also means retiring the tag disables the workflow, which is the
    /// behaviour an operator would expect from retiring it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
}

impl Approval {
    /// Whether no approval workflow is configured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tag.trim().is_empty()
    }
}

/// Attributes borrowed from a RELATED record, so a comparison can use them
/// (E11a).
///
/// The need is plain: two "J. Smith" records are indistinguishable until you
/// notice one works at Acme and the other does not. The employer is not on
/// either record — it is on the record their `employer_id` points at — so no
/// comparison can reach it, and the pair sits in the gray band forever.
///
/// # Why this is a join in `er-cli` and not a change to the engine
///
/// The obvious reading is that this belongs in the concat stage, which is what
/// the roadmap assumed. It does not have to: `concat_sql_single` projects
/// `input.columns`, so widening the standardized table BEFORE it is registered
/// as the engine's input carries the borrowed columns through untouched. That
/// keeps `dedupe-core` — and the four golden suites that read through its
/// concat SQL — completely out of this change, and it is why a config with no
/// `related:` block registers byte-identically to what it registers today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelatedFeature {
    /// The prefix the borrowed columns get, e.g. `employer` yields
    /// `employer_given_name`. Must be a valid identifier fragment: it becomes
    /// a column name, and a comparison references it by that name.
    pub prefix: String,
    /// The column on THIS record holding the related record's id.
    pub key_column: String,
    /// The source the key points into. Needed because `record_key` is
    /// `source:id` while a foreign-key column holds the bare id — without it
    /// the join would have to guess which source an id belongs to, and two
    /// sources using the same id space would silently cross-link.
    pub target_source: String,
    /// Which of the related record's standardized columns to borrow.
    ///
    /// An explicit list rather than "everything": every borrowed column widens
    /// the concat relation, which is the input to blocking and comparison, and
    /// a tenant who borrows forty columns to use two has paid for forty on
    /// every pass.
    pub attributes: Vec<String>,
}

/// The derived-feature block (E11a).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Features {
    /// One entry per related record a comparison needs to see.
    ///
    /// **One hop only.** Two hops is the incumbent's own ceiling and was
    /// considered; it is deferred because each hop multiplies the join against
    /// the standardized corpus, and a tenant cannot see that cost before
    /// paying it. One hop covers the case the feature exists for — the
    /// employer, the household head, the parent account.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<RelatedFeature>,
}

impl Features {
    /// Whether nothing is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.related.is_empty()
    }
}

impl RelatedFeature {
    /// The column name this feature contributes for `attribute`.
    #[must_use]
    pub fn column_for(&self, attribute: &str) -> String {
        format!("{}_{attribute}", self.prefix)
    }

    /// Every column this feature contributes, in declaration order.
    #[must_use]
    pub fn columns(&self) -> Vec<String> {
        self.attributes.iter().map(|a| self.column_for(a)).collect()
    }
}

/// The whole S6 document, validated. `config_hash` is NOT a field of it (S6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The entity type this config resolves. Defaults to `Person` and is skipped
    /// in serialisation when `Person`, so every existing (person) config hashes
    /// byte-identically — `config_hash` is unchanged. Not an S6 block.
    #[serde(default, skip_serializing_if = "EntityType::is_person")]
    pub entity_type: EntityType,
    /// The approval gate for automated merges (O5c). `skip_serializing_if` is
    /// load-bearing: the canonical document feeds `config_hash`, so an absent
    /// block must serialise to nothing and leave every existing tenant's hash
    /// unchanged — the rule V1, E3 and E11a each followed.
    #[serde(default, skip_serializing_if = "Approval::is_empty")]
    pub approval: Approval,
    /// What may answer the review queue after a run (#1613). Skipped when
    /// default, so a config without the block reads back without it.
    ///
    /// **Not part of `config_hash`**, unlike every other block, and that is a
    /// decision rather than an oversight: [`canonical_document`] removes it.
    /// `config_hash` is the run fingerprint's identity of *what a run
    /// computes*, and a change to it promotes the next incremental run to a
    /// full rebuild. This block acts on a run's output after the run and
    /// changes nothing the run computes, so hashing it would make switching
    /// the policy on cost a rebuild that produces the same corpus. It is still
    /// versioned: the published YAML carries it like any other block.
    #[serde(default, skip_serializing_if = "ReviewPolicy::is_default")]
    pub review: ReviewPolicy,
    pub tenant: String,
    pub thresholds: Thresholds,
    /// The matching ensemble: an ordered list of registry model names, each
    /// with its own threshold and combine mode (E5b). Empty means the
    /// single-model path — the org's one active model, scored at
    /// `thresholds.auto_merge` — which is what every config written before
    /// ensembles existed means, and why this is omitted from the canonical
    /// document when empty: `config_hash` stays byte-identical for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelSpec>,
    pub standardization: Standardization,
    /// Cleanse rules per canonical attribute, applied before standardization.
    /// Omitted from the canonical document when empty, so a config written
    /// before transforms existed hashes identically.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub transforms: Transforms,
    /// Reusable directed mappings. Empty is omitted to preserve older hashes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub replacement_dictionaries: ReplacementDictionaries,
    pub sources: BTreeMap<String, SourceSpec>,
    pub blocking: Vec<BlockingRule>,
    /// Maximum candidate pairs any single rule may generate in one match pass.
    /// Absent from older documents (and their canonical hashes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_candidate_pairs_per_rule: Option<u64>,
    /// Hard candidate rules. Omitted from the canonical document when empty, so
    /// every config written before constraints existed hashes identically.
    #[serde(default, skip_serializing_if = "MatchConstraints::is_empty")]
    pub constraints: MatchConstraints,
    pub comparisons: BTreeMap<String, ComparisonSpec>,
    /// Attribute pools compared cross-field (spec unit 1.9). Omitted from the
    /// canonical document when empty, so every config written before groups
    /// existed hashes byte-identically — the rule `constraints`, `segments`
    /// and `features` each followed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub comparison_groups: BTreeMap<String, ComparisonGroupSpec>,
    /// Named slices of the corpus a run may be restricted to. Omitted from the
    /// canonical document when empty, so a config written before segments
    /// existed hashes identically.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub segments: BTreeMap<String, String>,
    /// Attributes borrowed from related records (E11a). Omitted from the
    /// canonical document when empty, so every config written before derived
    /// features existed hashes byte-identically — the rule V1, E3 and E5b each
    /// followed.
    #[serde(default, skip_serializing_if = "Features::is_empty")]
    pub features: Features,
    /// How a per-record quality score is computed. Omitted from the canonical
    /// document when unset, so a config written before quality scoring existed
    /// hashes identically.
    #[serde(default, skip_serializing_if = "DataQuality::is_unset")]
    pub data_quality: DataQuality,
    pub survivorship: BTreeMap<String, Vec<String>>,
    /// Field sets that survive TOGETHER, from one member record (1.6c).
    ///
    /// Without this, every attribute is elected independently — so a golden
    /// record can take `given_name` from one source and `family_name` from
    /// another and describe a person who never existed. The `address` token has
    /// always been exactly this mechanism, hardcoded: six `addr_*` columns, one
    /// decision. Declaring a group generalises it to any field set.
    ///
    /// Keyed by the group's token, which is also the name its survivorship
    /// chain is declared under and the `attribute` its `golden_lineage` row
    /// carries. Naming `address` here overrides the built-in group.
    ///
    /// Omitted from the canonical document when empty, so every config written
    /// before groups existed hashes identically.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub survivorship_groups: BTreeMap<String, SurvivorshipGroup>,
    pub training: Training,
    pub storage: Storage,
    pub versions: Versions,
    pub generator: Generator,
    pub clustering: Clustering,
    pub coherence: Coherence,
    pub correction_pass: CorrectionPass,
}

/// A document that could not be read, parsed, or validated against S6. `code` is
/// the S4.0 exit status (2), matching Python's `ConfigValidationError`.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    // The serde error is the `#[from]` source; it is not interpolated here, so
    // a reporter walking `.source()` prints the line/column detail once.
    #[error("config is not valid YAML or does not match S6")]
    Parse(#[from] serde_norway::Error),
    #[error("{0} must be a finite number")]
    NonFiniteNumber(String),
    #[error("source name {0:?} must be nonempty and contain no ':'")]
    InvalidSourceName(String),
    #[error("survivorship_groups token {0:?} must match [A-Za-z_][A-Za-z0-9_]*")]
    InvalidSurvivorshipGroupToken(String),
    #[error("invalid replacement dictionary: {0}")]
    InvalidReplacementDictionary(String),
    #[error("{0}")]
    InvalidReviewPolicy(String),
}

impl ConfigError {
    #[must_use]
    pub fn code(&self) -> i32 {
        2
    }
}

/// Apply the S6.1 post-validation normalization and return the new document:
/// drop the `null` token from every `comparisons[*].levels` list, and make
/// `record_key ASC` the terminal element of every survivorship chain. Both are
/// part of the canonical document `config_hash` covers.
#[must_use]
pub fn normalize(mut config: Config) -> Config {
    for comparison in config.comparisons.values_mut() {
        comparison.levels.retain(Option::is_some);
    }
    for group in config.comparison_groups.values_mut() {
        group.levels.retain(Option::is_some);
    }
    for chain in config.survivorship.values_mut() {
        if chain.last().map(String::as_str) != Some(TERMINAL_SURVIVORSHIP_RULE) {
            chain.push(TERMINAL_SURVIVORSHIP_RULE.to_string());
        }
    }
    config
}

/// The attributes each source's mapping names MORE THAN ONCE in the document
/// text, keyed by source, each with every column the document gave it in
/// document order (#1612).
///
/// [`SourceSpec::columns`] cannot carry this: a YAML map that repeats a key
/// still parses, and the map keeps the LAST entry — so `email: Email` followed
/// by `email: WorkEmail` loads as the work address alone, with no error, and
/// the parsed config is the one thing that cannot say what was lost. This reads
/// the `sources` block as ordered pairs instead, before anything collapses
/// them.
///
/// Deliberately separate from [`load_config_str`] rather than a refusal inside
/// it: the loader also reads every published config at run time, and a
/// document that has been running with a repeated key must keep running until
/// someone publishes a fix. Validation and publish call this and refuse; the
/// dispatcher does not. A document that does not parse returns nothing — the
/// loader's own error is the one to report.
#[must_use]
pub fn repeated_source_attributes(yaml: &str) -> BTreeMap<String, Vec<(String, Vec<String>)>> {
    let Ok(doc) = serde_norway::from_str::<raw_mapping::Doc>(yaml) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (source, spec) in doc.sources.0 {
        let mut by_attribute: IndexMap<String, Vec<String>> = IndexMap::new();
        for (attribute, column) in spec.columns.0 {
            by_attribute.entry(attribute).or_default().push(column);
        }
        let repeated: Vec<(String, Vec<String>)> = by_attribute
            .into_iter()
            .filter(|(_, columns)| columns.len() > 1)
            .collect();
        if !repeated.is_empty() {
            out.insert(source, repeated);
        }
    }
    out
}

/// The `sources` block read as ordered pairs, keeping every repeated key.
mod raw_mapping {
    use std::fmt;
    use std::marker::PhantomData;

    use serde::Deserialize;
    use serde::de::{Deserializer, MapAccess, Visitor};

    #[derive(Deserialize)]
    pub struct Doc {
        #[serde(default)]
        pub sources: Pairs<Source>,
    }

    #[derive(Deserialize)]
    pub struct Source {
        #[serde(default)]
        pub columns: Pairs<String>,
    }

    /// A YAML map as the list of entries it was written as.
    pub struct Pairs<V>(pub Vec<(String, V)>);

    impl<V> Default for Pairs<V> {
        fn default() -> Self {
            Self(Vec::new())
        }
    }

    impl<'de, V: Deserialize<'de>> Deserialize<'de> for Pairs<V> {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct PairVisitor<V>(PhantomData<V>);
            impl<'de, V: Deserialize<'de>> Visitor<'de> for PairVisitor<V> {
                type Value = Pairs<V>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a map")
                }
                fn visit_unit<E>(self) -> Result<Self::Value, E> {
                    Ok(Pairs(Vec::new()))
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                    let mut entries = Vec::new();
                    while let Some((key, value)) = map.next_entry::<String, V>()? {
                        entries.push((key, value));
                    }
                    Ok(Pairs(entries))
                }
            }
            deserializer.deserialize_map(PairVisitor(PhantomData))
        }
    }
}

/// Parse an S6 document from YAML text and apply S6.1 normalization — the form
/// `config_hash` is computed over. (Full V1–V16 validation is not yet ported.)
pub fn load_config_str(yaml: &str) -> Result<Config, ConfigError> {
    let config: Config = serde_norway::from_str(yaml)?;
    dictionaries::validate(&config).map_err(ConfigError::InvalidReplacementDictionary)?;
    if let Some(source) = config
        .sources
        .keys()
        .find(|source| source.is_empty() || source.contains(':'))
    {
        return Err(ConfigError::InvalidSourceName(source.clone()));
    }
    if let Some(token) = config
        .survivorship_groups
        .keys()
        .find(|token| !is_sql_identifier_fragment(token))
    {
        return Err(ConfigError::InvalidSurvivorshipGroupToken(token.clone()));
    }
    if let Some(field) = nonfinite_number_field(&config) {
        return Err(ConfigError::NonFiniteNumber(field));
    }
    if let Some(reason) = config.review.ai.invalid() {
        return Err(ConfigError::InvalidReviewPolicy(reason));
    }
    Ok(normalize(config))
}

/// Return the first nonfinite numeric field with a path an author can find in
/// the YAML. JSON serialisation maps NaN and infinities to `null`, so this must
/// run before a document is hashed or stored as a version.
fn nonfinite_number_field(config: &Config) -> Option<String> {
    let check = |value: f64, path: &str| (!value.is_finite()).then(|| path.to_string());
    let check_optional = |value: Option<f64>, path: &str| value.and_then(|v| check(v, path));

    check(config.thresholds.auto_merge, "thresholds.auto_merge")
        .or_else(|| check(config.thresholds.review_low, "thresholds.review_low"))
        .or_else(|| check(config.review.ai.min_confidence, "review.ai.min_confidence"))
        .or_else(|| {
            check_optional(
                config.thresholds.full_agreement_bits,
                "thresholds.full_agreement_bits",
            )
        })
        .or_else(|| {
            check_optional(
                config.thresholds.disagreement_ratio,
                "thresholds.disagreement_ratio",
            )
        })
        .or_else(|| {
            config.models.iter().enumerate().find_map(|(i, model)| {
                check_optional(model.threshold, &format!("models[{i}].threshold"))
            })
        })
        .or_else(|| {
            config.comparisons.iter().find_map(|(name, comparison)| {
                check_optional(comparison.weight, &format!("comparisons.{name}.weight"))
            })
        })
        .or_else(|| {
            config.comparison_groups.iter().find_map(|(name, group)| {
                check_optional(group.weight, &format!("comparison_groups.{name}.weight"))
            })
        })
        .or_else(|| check(config.training.recall, "training.recall"))
        .or_else(|| {
            check(
                config.clustering.cut_protect_probability,
                "clustering.cut_protect_probability",
            )
        })
        .or_else(|| {
            config
                .data_quality
                .completeness
                .iter()
                .find_map(|(name, value)| {
                    check(*value, &format!("data_quality.completeness.{name}"))
                })
        })
        .or_else(|| {
            check(
                config.data_quality.weights.completeness,
                "data_quality.weights.completeness",
            )
        })
        .or_else(|| {
            check(
                config.data_quality.weights.validity,
                "data_quality.weights.validity",
            )
        })
        .or_else(|| {
            check(
                config.data_quality.weights.freshness,
                "data_quality.weights.freshness",
            )
        })
}

/// The canonical JSON serialisation S5.2 hashes: sorted keys, compact separators,
/// UTF-8, no ASCII escaping. Routing through `serde_json::Value` (a `BTreeMap`
/// object) is what sorts the keys, matching Python's `json.dumps(sort_keys=True,
/// separators=(",", ":"), ensure_ascii=False)` over `model_dump(mode="json")`.
///
/// The caller passes the NORMALIZED document (what [`load_config_str`] returns).
#[must_use]
pub fn canonical_document(config: &Config) -> String {
    assert!(
        nonfinite_number_field(config).is_none(),
        "config contains a nonfinite numeric field"
    );
    let mut value = serde_json::to_value(config).expect("Config serialises to JSON");
    // The review policy is versioned but not hashed; see `Config::review`.
    if let Some(document) = value.as_object_mut() {
        document.remove("review");
    }
    serde_json::to_string(&value).expect("JSON value serialises")
}

/// SHA-256 hex digest of [`canonical_document`] (S5.2).
#[must_use]
pub fn config_hash(config: &Config) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_document(config).as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_YAML: &str = include_str!("../tests/fixtures/default.yaml");

    /// #1612: a mapping that names an attribute twice still loads, keeping the
    /// last column — so the repeat is read from the text, where it survives.
    #[test]
    fn a_repeated_mapping_key_is_read_from_the_text_the_loader_collapses() {
        assert!(repeated_source_attributes(DEFAULT_YAML).is_empty());
        let (source, spec) = load_config_str(DEFAULT_YAML)
            .unwrap()
            .sources
            .into_iter()
            .next()
            .unwrap();
        let email = spec.columns["email"].clone();
        let line = DEFAULT_YAML
            .lines()
            .find(|l| l.trim_start().starts_with("email:") && l.trim_end().ends_with(&email))
            .expect("the fixture maps email on its own line");
        let indent = &line[..line.len() - line.trim_start().len()];
        let doubled = DEFAULT_YAML.replacen(
            &format!("{line}\n"),
            &format!("{line}\n{indent}email: work_email\n"),
            1,
        );
        // The loader accepts it and keeps the last column, silently.
        let loaded = load_config_str(&doubled).unwrap();
        assert_eq!(loaded.sources[&source].columns["email"], "work_email");
        // The text still says what was lost.
        let repeated = repeated_source_attributes(&doubled);
        assert_eq!(
            repeated.get(&source),
            Some(&vec![(
                "email".to_string(),
                vec![email, "work_email".to_string()]
            )]),
            "{repeated:?}"
        );
        assert!(repeated_source_attributes("sources: [").is_empty());
    }

    #[test]
    fn ignore_words_renders_a_token_filter_against_the_seeded_map() {
        let rule = TransformRule::IgnoreWords {
            dictionary: "legal_suffixes".to_string(),
        };
        let sql = rule.apply_sql("payload ->> 'company_name'");
        // Token-wise, case-insensitive, verbatim output, NULL-propagating —
        // and reading the seeded map macro, never an inlined word list. NOT a
        // subquery: DuckDB's binder rejects those inside lambdas.
        assert!(
            sql.contains("list_filter(string_split(payload ->> 'company_name', ' '), lambda w:")
        );
        assert!(
            sql.contains(
                "list_contains(er_ignore_words(), 'legal_suffixes' || chr(31) || lower(w))"
            )
        );
        assert!(sql.contains("lower(w)"));
        assert!(sql.starts_with("array_to_string("));
        assert!(sql.ends_with(", ' ')"));

        // The dictionary name is a tenant-authored literal — quote-escaped.
        let evil = TransformRule::IgnoreWords {
            dictionary: "x' or '1'='1".to_string(),
        };
        assert!(evil.apply_sql("v").contains("'x'' or ''1''=''1'"));
    }

    #[test]
    fn blocks_and_constants() {
        assert_eq!(CONFIG_BLOCKS.len(), 22);
        assert_eq!(CONFIG_BLOCKS[0], "tenant");
        assert_eq!(CONFIG_BLOCKS[21], "correction_pass");
        assert!(CONFIG_BLOCKS.contains(&"replacement_dictionaries"));
        // `models` sits beside `thresholds` because it refines the same
        // decision — what probability merges — one threshold per member
        // instead of one for the corpus.
        assert!(CONFIG_BLOCKS.contains(&"models"));
        // `constraints` sits beside `blocking` because it changes the same
        // thing — which pairs are candidates — and so carries the same publish
        // tier.
        assert!(CONFIG_BLOCKS.contains(&"constraints"));
        // `segments` sits after `comparisons` because it changes neither what a
        // pair scores nor which pairs are candidates — only how much of the
        // corpus one run re-scores.
        assert!(CONFIG_BLOCKS.contains(&"segments"));
        // `comparison_groups` sits beside `comparisons` because it changes the
        // same thing — what a pair scores — and so carries the same publish
        // tier.
        assert!(CONFIG_BLOCKS.contains(&"comparison_groups"));
        // `features` sits after `sources` and before `blocking` because it
        // widens the RECORD — the borrowed columns have to exist before a
        // blocking rule or a comparison can name them, and document order is
        // the order a reader builds the thing up in.
        assert!(CONFIG_BLOCKS.contains(&"features"));
        assert_eq!(CANONICAL_ATTRIBUTES.len(), 9);
        assert_eq!(TERMINAL_SURVIVORSHIP_RULE, "record_key ASC");
    }

    #[test]
    fn an_absent_member_threshold_hashes_identically() {
        // E5b-2c's `config_hash` obligation. A member with no threshold means
        // `thresholds.auto_merge`, which is what every member meant before the
        // field existed — so adding it must not promote an existing config's
        // publish to a re-score. Asserted on the canonical document, which is
        // what the hash is taken over, rather than on the field.
        let mut config = load_config_str(DEFAULT_YAML).unwrap();
        let before = config_hash(&config);
        config.models.push(ModelSpec {
            name: "strict".to_string(),
            threshold: None,
            mode: CombineMode::default(),
        });
        let doc = canonical_document(&config);
        assert!(
            !doc.contains("\"threshold\""),
            "an absent member threshold must not appear in the canonical document"
        );
        // A DECLARED threshold does move it, or the field would be unhashed
        // config — the shape this program has already removed twice.
        config.models[0].threshold = Some(0.99);
        assert_ne!(before, config_hash(&config));
        assert!(canonical_document(&config).contains("\"threshold\""));
    }

    /// The same `config_hash` obligation as the member threshold above, for the
    /// score scale.
    ///
    /// This one carries more weight than most: `full_agreement_bits` decides
    /// every m/u a compiled model carries, so if an absent value serialised
    /// — even as `null` — every existing tenant's hash would move, every
    /// compiled model would be rebuilt, and every committed golden would have to
    /// be regenerated. The whole point of making it optional is that today's
    /// behaviour is byte-identical.
    #[test]
    fn an_absent_score_scale_hashes_identically() {
        let mut config = load_config_str(DEFAULT_YAML).unwrap();
        let before = config_hash(&config);
        assert!(
            config.thresholds.full_agreement_bits.is_none()
                && config.thresholds.disagreement_ratio.is_none(),
            "the committed fixture must not declare a scale, or this proves nothing"
        );
        let doc = canonical_document(&config);
        assert!(
            !doc.contains("full_agreement_bits") && !doc.contains("disagreement_ratio"),
            "an absent scale must not appear in the canonical document: {doc}"
        );

        // And a DECLARED scale does move the hash — it changes every level's
        // m/u, so a config that set it and hashed the same would be unhashed
        // config driving the model.
        config.thresholds.full_agreement_bits = Some(22.0);
        assert_ne!(
            before,
            config_hash(&config),
            "a declared scale must be hashed, or it would change the model without \
             changing the version"
        );
        assert!(canonical_document(&config).contains("full_agreement_bits"));

        // The other half independently, so neither rides on the other.
        let mut only_ratio = load_config_str(DEFAULT_YAML).unwrap();
        only_ratio.thresholds.disagreement_ratio = Some(0.5);
        assert_ne!(before, config_hash(&only_ratio));
    }

    #[test]
    fn account_attribute_set() {
        assert_eq!(ACCOUNT_CANONICAL_ATTRIBUTES.len(), 7);
        assert_eq!(
            canonical_attributes(EntityType::Person),
            &CANONICAL_ATTRIBUTES
        );
        assert_eq!(
            canonical_attributes(EntityType::Account),
            &ACCOUNT_CANONICAL_ATTRIBUTES
        );
        assert!(EntityType::default().is_person());
        assert!(!EntityType::Account.is_person());
    }

    #[test]
    fn an_empty_models_block_serialises_away() {
        // The obligation `skip_serializing_if` exists for: every config written
        // before ensembles must hash byte-identically, so publishing one is not
        // silently promoted to a tier-B re-score and no `std_hashes` golden
        // moves. Asserted on the canonical document (what `config_hash` is taken
        // over), not just on the field.
        let config = load_config_str(DEFAULT_YAML).unwrap();
        assert!(config.models.is_empty(), "the fixture declares no ensemble");
        let doc = canonical_document(&config);
        assert!(
            !doc.contains("\"models\""),
            "an empty models block must not appear in the canonical document"
        );
        // And a declared ensemble DOES move the hash — otherwise the block
        // would be unhashed config, which is worse than no block at all.
        let mut with_models = config.clone();
        with_models.models.push(ModelSpec {
            name: "strict".to_string(),
            threshold: None,
            mode: CombineMode::default(),
        });
        assert_ne!(
            config_hash(&config),
            config_hash(&with_models),
            "declaring an ensemble must change config_hash"
        );
        // A member that takes every default serialises to just its name, so the
        // document stays as small as what it actually says.
        let doc = canonical_document(&with_models);
        assert!(
            doc.contains(r#""models":[{"name":"strict"}]"#),
            "defaults must not be written out, got {doc}"
        );
    }

    #[test]
    fn person_entity_type_serialises_away() {
        // The default (Person) entity_type must not appear in the canonical
        // document, so every existing person config hashes byte-identically.
        let config = load_config_str(DEFAULT_YAML).unwrap();
        assert!(config.entity_type.is_person());
        assert!(!canonical_document(&config).contains("entity_type"));
    }

    #[test]
    fn normalize_appends_terminal_and_drops_nulls() {
        let mut config = load_config_str(DEFAULT_YAML).unwrap();
        // every survivorship chain ends with the terminal rule exactly once
        for chain in config.survivorship.values() {
            assert_eq!(chain.last().unwrap(), TERMINAL_SURVIVORSHIP_RULE);
            assert_eq!(
                chain
                    .iter()
                    .filter(|r| *r == TERMINAL_SURVIVORSHIP_RULE)
                    .count(),
                1
            );
        }
        // normalization is idempotent
        let once = config_hash(&config);
        config = normalize(config);
        assert_eq!(once, config_hash(&config));
        // no null levels survive
        for comparison in config.comparisons.values() {
            assert!(comparison.levels.iter().all(Option::is_some));
        }
    }

    #[test]
    fn source_columns_preserve_declared_order() {
        // ingest's content_hash hashes columns.values() in YAML order, which is
        // the canonical-attribute order, NOT sorted — a sorted map would reorder
        // (addr_city would come first) and break the ingest preimage.
        let config = load_config_str(DEFAULT_YAML).unwrap();
        let crm = &config.sources["crm"];
        let order: Vec<&str> = crm.columns.keys().map(String::as_str).collect();
        assert_eq!(
            order,
            vec![
                "given_name",
                "family_name",
                "email",
                "phone",
                "address_line",
                "addr_city",
                "addr_region",
                "addr_postal",
                "birth_date",
            ]
        );
    }

    #[test]
    fn deny_unknown_fields() {
        let err = load_config_str("tenant: x\nnot_a_block: 1\n").unwrap_err();
        assert_eq!(err.code(), 2);
    }

    #[test]
    fn comparison_groups_parse_and_normalize() {
        let yaml = format!(
            "{DEFAULT_YAML}\ncomparison_groups:\n  any_phone:\n    attributes: [phone, mobile_phone]\n    levels: [exact, null]\n    weight: 20\n"
        );
        let config = load_config_str(&yaml).unwrap();
        let group = &config.comparison_groups["any_phone"];
        assert_eq!(group.attributes, vec!["phone", "mobile_phone"]);
        // The explicit `null` token is dropped by S6.1 normalization, as on a
        // per-column comparison.
        assert_eq!(group.levels, vec![Some("exact".to_string())]);
        assert_eq!(group.weight, Some(20.0));
        assert!(!group.tf);
        assert_eq!(group.null_policy, NullPolicy::Never);
    }

    #[test]
    fn absent_comparison_groups_hash_identically() {
        // The rule every optional block follows: an absent block serialises to
        // nothing, so a config written before groups existed keeps its
        // `config_hash` — and is not promoted to a re-score by this field
        // existing. A DECLARED group must move the hash, or it would be
        // unhashed config.
        let config = load_config_str(DEFAULT_YAML).unwrap();
        let before = config_hash(&config);
        assert!(!canonical_document(&config).contains("comparison_groups"));

        let yaml = format!(
            "{DEFAULT_YAML}\ncomparison_groups:\n  any_phone:\n    attributes: [phone, mobile_phone]\n    levels: [exact]\n"
        );
        let grouped = load_config_str(&yaml).unwrap();
        assert_ne!(before, config_hash(&grouped));
    }
}
