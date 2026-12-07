//! P013–P017 — does a source deliver rows at the dataset's grain?
//!
//! A dataset resolves ONE kind of thing: an account dataset ends in one golden
//! record per account, a person dataset in one per person. That is its grain,
//! and it is fixed when the dataset is created (`datasets.entity_type`). Every
//! source is then trusted to deliver rows at that grain, keyed by the column
//! its mapping names as `record_id_column` — and before these rules nothing
//! checked either half:
//!
//! * a record key that repeats inside one delivery makes two rows collapse into
//!   one record, and the losing row is gone with no error anywhere;
//! * a key column that is missing or blank makes a row unaddressable;
//! * a contacts export mapped into an account dataset has many rows per
//!   company, so the "duplicates" the engine merges are really colleagues;
//! * a mapping that names an attribute twice keeps only the last column.
//!
//! The first two, and the last, are marked [`RuleInfo::blocks`]: they predict
//! lost rows or a silently discarded mapping, so `config/validate` reports the
//! config invalid and publish refuses it. The grain-fit rule only warns — a
//! heavily duplicated account file and a contacts file look alike from the
//! counts alone, and refusing the first would teach people to distrust the
//! gate.
//!
//! Every message COUNTS keys and never lists them. A record key is often an
//! email or a customer number, and a finding is rendered to viewers and stored
//! in the lake beside the profile; counting is all the remedy needs.

use serde_json::json;

use crate::{Code, Finding, GrainRule, RuleInfo, Severity};

/// What one golden record is in a dataset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grain {
    /// One golden record per person.
    Person,
    /// One golden record per account (a company, household or site).
    Account,
}

impl Grain {
    /// From a dataset's `entity_type`, `None` for anything else.
    #[must_use]
    pub fn parse(entity_type: &str) -> Option<Self> {
        match entity_type {
            "person" => Some(Self::Person),
            "account" => Some(Self::Account),
            _ => None,
        }
    }

    /// The thing one golden record stands for.
    #[must_use]
    pub fn noun(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Account => "account",
        }
    }

    /// The grain as a sentence fragment: "one golden record per account".
    #[must_use]
    pub fn golden_record(self) -> String {
        format!("one golden record per {}", self.noun())
    }

    /// The canonical attributes that identify one entity at this grain,
    /// strongest first. Their repetition inside one delivery is what P015
    /// measures.
    ///
    /// A domain before a company name for accounts: two branches of one
    /// company share a domain far more reliably than they share a spelling.
    /// Email alone for people: a name repeats legitimately (two John Smiths),
    /// an address repeats in every household, and a phone in every office.
    #[must_use]
    pub fn key_attributes(self) -> &'static [&'static str] {
        match self {
            Self::Person => &["email"],
            Self::Account => &["domain", "company_name"],
        }
    }
}

/// How often one grain-identifying column repeats inside a delivery.
#[derive(Debug, Clone, PartialEq)]
pub struct GrainColumnMeasure {
    /// The canonical attribute (`domain`, `company_name`, `email`).
    pub attribute: String,
    /// The delivered column the source maps it from.
    pub column: String,
    /// Rows where the column is neither NULL nor blank.
    pub populated_rows: i64,
    /// Distinct values among those rows, compared trimmed and case-folded so
    /// "Acme" and "ACME " count once.
    pub distinct_values: i64,
}

impl GrainColumnMeasure {
    /// Rows per distinct value, `None` when nothing is populated.
    #[must_use]
    pub fn rows_per_value(&self) -> Option<f64> {
        (self.distinct_values > 0).then(|| self.populated_rows as f64 / self.distinct_values as f64)
    }
}

/// What a source's latest delivery looked like, measured.
///
/// The LATEST delivery, not the source's whole history: `raw_records` keeps
/// every version of every record, so the same key appearing in two deliveries
/// is an update, which is correct. Only a key repeating inside ONE delivery
/// loses a row.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryMeasure {
    /// The ingest batch measured.
    pub batch: String,
    /// Live rows in that delivery.
    pub rows: i64,
    /// Every column name the delivery carried, sorted.
    pub columns: Vec<String>,
    /// Rows whose record-key column is NULL or blank. Zero, and meaningless,
    /// when the column is not delivered at all.
    pub key_blank_rows: i64,
    /// Distinct non-blank key values that appear on more than one row.
    pub duplicated_keys: i64,
    /// Rows carrying one of those keys.
    pub rows_in_duplicated_keys: i64,
    /// The grain-identifying columns the source maps, as measured.
    pub grain_columns: Vec<GrainColumnMeasure>,
}

impl DeliveryMeasure {
    /// Whether the delivery carried this column.
    #[must_use]
    pub fn has_column(&self, column: &str) -> bool {
        self.columns.iter().any(|c| c == column)
    }
}

/// Everything a grain rule sees about one source.
pub struct GrainContext<'a> {
    pub grain: Grain,
    /// The source's name in the config.
    pub source: &'a str,
    /// The column the config names as the source's record key.
    pub record_id_column: &'a str,
    /// Canonical attribute -> delivered column, in declared order.
    pub mapping: &'a [(String, String)],
    /// Attributes the DOCUMENT maps more than once, with every column it gave
    /// each, in document order. A parsed config cannot carry these — the map
    /// keeps the last entry — so a caller that only has a parsed config passes
    /// an empty slice and P016 stays silent.
    pub repeated_attributes: &'a [(String, Vec<String>)],
    /// The latest delivery, measured; `None` when the source has delivered
    /// nothing yet, or the caller did not measure.
    pub delivery: Option<&'a DeliveryMeasure>,
}

/// Up to `limit` names, backticked, with a count of the rest.
fn name_list(names: &[String], limit: usize) -> String {
    let shown: Vec<String> = names.iter().take(limit).map(|n| format!("`{n}`")).collect();
    let rest = names.len().saturating_sub(limit);
    if rest == 0 {
        shown.join(", ")
    } else {
        format!("{} and {rest} more", shown.join(", "))
    }
}

const P013_GOOD: &str = "`AccountId` keys source `crm`: 1000 rows in its latest delivery, \
                         1000 distinct keys.";
const P013_BAD: &str = "`Email` keys source `contacts`, but 37 key values each appear on more \
                        than one row (84 of 1000 rows). Rows that share a key collapse into one \
                        record and the others are lost without an error.";

/// P013 — the record key names one row.
pub struct RecordKeyIsUnique;

impl GrainRule for RecordKeyIsUnique {
    fn info(&self) -> RuleInfo {
        RuleInfo {
            code: Code("P013"),
            title: "a source's record key is unique within a delivery",
            explain: "A record's identity is `source:id`, where the id comes from the column the \
                      source mapping names as `record_id_column`. When two rows of one delivery \
                      carry the same id they are the same record as far as every later stage is \
                      concerned: standardization keeps one version and the other row is gone — \
                      no error at ingest, no gap in a count anyone reads, just fewer records \
                      than were sent. That is why this rule blocks a publish rather than \
                      advising: everything downstream of a lost row is computed without it. \
                      The check is scoped to the source's LATEST delivery because the same key \
                      arriving again in a later delivery is an update, which is correct. The \
                      finding counts the repeated keys and the rows they cover and never lists \
                      the keys themselves — a record key is often an email or a customer number, \
                      and the count is all the remedy needs.",
            conforming: P013_GOOD,
            violating: P013_BAD,
            severity: Severity::Error,
            blocks: true,
        }
    }

    fn check(&self, ctx: &GrainContext<'_>) -> Vec<Finding> {
        let Some(d) = ctx.delivery else {
            return Vec::new();
        };
        if d.duplicated_keys == 0 || !d.has_column(ctx.record_id_column) {
            return Vec::new();
        }
        vec![Finding::new(
            &self.info(),
            ctx.record_id_column,
            format!(
                "`{column}` is source `{source}`'s record key, but {keys} key value{s} each \
                 appear on more than one row ({dup_rows} of {rows} rows in its latest \
                 delivery). Rows that share a key collapse into one record and the others are \
                 lost without an error — choose a column that is unique per {noun} as \
                 `record_id_column`, or remove the repeats from the export.",
                column = ctx.record_id_column,
                source = ctx.source,
                keys = d.duplicated_keys,
                s = if d.duplicated_keys == 1 { "" } else { "s" },
                dup_rows = d.rows_in_duplicated_keys,
                rows = d.rows,
                noun = ctx.grain.noun(),
            ),
            json!({
                "source": ctx.source,
                "record_id_column": ctx.record_id_column,
                "batch": d.batch,
                "rows": d.rows,
                "duplicated_keys": d.duplicated_keys,
                "rows_in_duplicated_keys": d.rows_in_duplicated_keys,
            }),
        )]
    }
}

const P014_GOOD: &str = "`AccountId` keys source `crm` and is populated on all 1000 rows of its \
                         latest delivery.";
const P014_BAD: &str = "`CustomerNo` keys source `erp`, but it is blank on 12 of 1000 rows — a \
                        row without a key cannot be ingested or addressed.";

/// P014 — the record key is there to read.
pub struct RecordKeyIsDeliveredAndPopulated;

impl GrainRule for RecordKeyIsDeliveredAndPopulated {
    fn info(&self) -> RuleInfo {
        RuleInfo {
            code: Code("P014"),
            title: "a source's record key column is delivered and populated on every row",
            explain: "Ingest refuses a delivery with a row it cannot key, so a record-key \
                      column that the export does not carry, or leaves blank on some rows, \
                      fails every run against that source — minutes after the person who chose \
                      the column has moved on, in a job receipt rather than where the choice was \
                      made. The rule reads the latest delivery against the column the config \
                      names, which is what makes it useful before a publish: a draft that \
                      switches `record_id_column` to a column the data does not support is \
                      refused at validation instead of at the next import. Blank is counted \
                      apart from absent because the remedies differ — a misspelled column name \
                      is fixed in the mapping, a sparsely filled one in the source system.",
            conforming: P014_GOOD,
            violating: P014_BAD,
            severity: Severity::Error,
            blocks: true,
        }
    }

    fn check(&self, ctx: &GrainContext<'_>) -> Vec<Finding> {
        let Some(d) = ctx.delivery else {
            return Vec::new();
        };
        let column = ctx.record_id_column;
        if column.trim().is_empty() {
            // The mapping check reports an empty `record_id_column` already;
            // saying "the column `` is not delivered" would only confuse it.
            return Vec::new();
        }
        if !d.has_column(column) {
            return vec![Finding::new(
                &self.info(),
                column,
                format!(
                    "`{column}` is source `{source}`'s record key, but its latest delivery has \
                     no such column (it delivers {delivered}) — every row would be refused at \
                     ingest. Set `record_id_column` to a delivered column that is unique per \
                     {noun}.",
                    source = ctx.source,
                    delivered = name_list(&d.columns, 8),
                    noun = ctx.grain.noun(),
                ),
                json!({
                    "source": ctx.source,
                    "record_id_column": column,
                    "batch": d.batch,
                    "rows": d.rows,
                    "delivered": false,
                }),
            )];
        }
        if d.key_blank_rows == 0 {
            return Vec::new();
        }
        vec![Finding::new(
            &self.info(),
            column,
            format!(
                "`{column}` is source `{source}`'s record key, but it is blank on {blank} of \
                 {rows} rows in its latest delivery — a row without a key cannot be ingested or \
                 addressed. Fill the key in the source system, or choose a column populated on \
                 every row.",
                source = ctx.source,
                blank = d.key_blank_rows,
                rows = d.rows,
            ),
            json!({
                "source": ctx.source,
                "record_id_column": column,
                "batch": d.batch,
                "rows": d.rows,
                "delivered": true,
                "blank_rows": d.key_blank_rows,
            }),
        )]
    }
}

/// Below this many populated rows the repetition of a grain column says
/// nothing: five rows of one company in a ten-row test file is a test file.
pub const MIN_GRAIN_ROWS: i64 = 20;

/// Rows per value at which repetition ALONE suggests the wrong grain. Three,
/// because a real account or person export with duplicates — the thing this
/// product exists to resolve — rarely averages past two copies of everything.
pub const FINER_GRAIN_RATIO: f64 = 3.0;

/// Rows per value at which repetition plus columns shaped like a finer grain
/// (a contact's first name in an account export) is enough.
pub const FINER_GRAIN_RATIO_WITH_EVIDENCE: f64 = 1.5;

/// Column names, normalized to lower-case alphanumerics, that carry a PERSON's
/// attributes. Seen in an account dataset's delivery they are the evidence that
/// a row is one contact rather than one account.
///
/// Deliberately without `email` and `phone`: an accounts export routinely
/// carries a company's main address and switchboard, so those would corroborate
/// a contacts file and an accounts file equally.
const PERSON_COLUMNS: &[&str] = &[
    "firstname",
    "givenname",
    "fname",
    "forename",
    "lastname",
    "surname",
    "familyname",
    "lname",
    "middlename",
    "fullname",
    "contactname",
    "contactfirstname",
    "contactlastname",
    "salutation",
    "jobtitle",
    "title",
    "birthdate",
    "dateofbirth",
    "dob",
    "gender",
    "mobile",
    "mobilephone",
];

fn normalized(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The delivered columns that look like a finer grain than the dataset's.
///
/// Public for source analysis (#1614), which names the same evidence for a
/// sample that has no delivery to measure.
#[must_use]
pub fn finer_grain_columns(grain: Grain, delivered: &[String]) -> Vec<String> {
    match grain {
        Grain::Account => delivered
            .iter()
            .filter(|c| PERSON_COLUMNS.contains(&normalized(c).as_str()))
            .cloned()
            .collect(),
        // A person's grain has nothing finer in the canonical model: an order
        // or activity export is recognised by its key repeating, not by a
        // column name, so only the ratio speaks.
        Grain::Person => Vec::new(),
    }
}

const P015_GOOD: &str = "Source `crm` in an account dataset: `Website` (domain) carries 980 \
                         distinct values over 1000 rows — 1.02 rows per account.";
const P015_BAD: &str = "Source `contacts` in an account dataset: `Company` (company_name) \
                        repeats 8.3 rows per value (1000 rows, 120 distinct) and the delivery \
                        carries person columns `FirstName`, `LastName`, `Title` — one row per \
                        contact, not one per account.";

/// P015 — rows look like the dataset's grain.
pub struct RowsAreAtTheDatasetGrain;

impl GrainRule for RowsAreAtTheDatasetGrain {
    fn info(&self) -> RuleInfo {
        RuleInfo {
            code: Code("P015"),
            title: "a source delivers about one row per entity of the dataset's grain",
            explain: "An account dataset ends in one golden record per account. Feed it a \
                      contacts export and every company arrives as many rows, so what the \
                      engine merges are colleagues, and the golden record is a blend of five \
                      people's phone numbers attached to one company. Nothing fails — the run \
                      is green and the merge rate looks excellent — which is why it has to be \
                      said before the run. The signal is the column that identifies one entity \
                      at the grain (domain or company name for an account, email for a \
                      person) repeating in the latest delivery: three rows per value on its \
                      own, or one and a half when the delivery also carries columns shaped like \
                      a finer grain (a first name, a job title) in an account dataset. It warns \
                      rather than blocks because heavy duplication of the right grain looks \
                      the same from the counts — resolving duplicates is the product — and a \
                      gate that refused a genuinely messy accounts file would be a gate people \
                      learn to route around. The finding names the repeating column and the \
                      corroborating ones, so the reader can tell which case they are in.",
            conforming: P015_GOOD,
            violating: P015_BAD,
            severity: Severity::Warning,
            blocks: false,
        }
    }

    fn check(&self, ctx: &GrainContext<'_>) -> Vec<Finding> {
        let Some(d) = ctx.delivery else {
            return Vec::new();
        };
        let Some((worst, ratio)) = d
            .grain_columns
            .iter()
            .filter(|g| g.populated_rows >= MIN_GRAIN_ROWS)
            .filter_map(|g| g.rows_per_value().map(|r| (g, r)))
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        else {
            return Vec::new();
        };
        let evidence = finer_grain_columns(ctx.grain, &d.columns);
        let threshold = if evidence.is_empty() {
            FINER_GRAIN_RATIO
        } else {
            FINER_GRAIN_RATIO_WITH_EVIDENCE
        };
        if ratio < threshold {
            return Vec::new();
        }
        let noun = ctx.grain.noun();
        let measured = format!(
            "`{column}` ({attribute}) repeats {ratio:.1} rows per value ({rows} rows, {distinct} \
             distinct)",
            column = worst.column,
            attribute = worst.attribute,
            rows = worst.populated_rows,
            distinct = worst.distinct_values,
        );
        let message = if evidence.is_empty() {
            format!(
                "Source `{source}` may not be one row per {noun}: in its latest delivery \
                 {measured}. If the export is one row per {noun}, that is heavy duplication \
                 resolution will merge; if it is one row per contact, order or activity, it is \
                 finer than this dataset's grain ({golden}) — map a source with one row per \
                 {noun}.",
                source = ctx.source,
                golden = ctx.grain.golden_record(),
            )
        } else {
            format!(
                "Source `{source}` looks finer than one row per {noun}: {measured}, and the \
                 delivery carries person columns {columns}. This dataset resolves to {golden}, \
                 so these rows would merge people into their {noun} — map an export with one \
                 row per {noun}, or resolve these rows in a person dataset.",
                source = ctx.source,
                columns = name_list(&evidence, 6),
                golden = ctx.grain.golden_record(),
            )
        };
        vec![Finding::new(
            &self.info(),
            &worst.column,
            message,
            json!({
                "source": ctx.source,
                "grain": noun,
                "batch": d.batch,
                "attribute": worst.attribute,
                "column": worst.column,
                "populated_rows": worst.populated_rows,
                "distinct_values": worst.distinct_values,
                "rows_per_value": ratio,
                "finer_grain_columns": evidence,
                "threshold": threshold,
            }),
        )]
    }
}

const P016_GOOD: &str = "Source `crm` maps `email: Email` once.";
const P016_BAD: &str = "Source `crm` maps `email` twice, to `Email` and then `WorkEmail` — YAML \
                        keeps the last, so `Email` is silently ignored.";

/// P016 — one column per attribute.
pub struct EachAttributeHasOneColumn;

impl GrainRule for EachAttributeHasOneColumn {
    fn info(&self) -> RuleInfo {
        RuleInfo {
            code: Code("P016"),
            title: "a source maps each canonical attribute from exactly one column",
            explain: "A source mapping is a YAML map from canonical attribute to delivered \
                      column, and a YAML map that names a key twice does not fail to parse: \
                      the loader keeps the last entry and drops the rest without a word. So a \
                      mapping written as `email: Email` and, further down, `email: WorkEmail` \
                      matches on the work address alone, and the author — who wrote both lines \
                      — has no way to find out. The parsed config cannot see this, because by \
                      then the first line is gone; the rule reads the document text, which is \
                      why it runs at validation and publish and never in a profile. It blocks \
                      because the document says two things and the engine does one of them; \
                      the fix is to choose, or to clean the second column into the first with a \
                      transform.",
            conforming: P016_GOOD,
            violating: P016_BAD,
            severity: Severity::Error,
            blocks: true,
        }
    }

    fn check(&self, ctx: &GrainContext<'_>) -> Vec<Finding> {
        ctx.repeated_attributes
            .iter()
            .filter(|(_, columns)| columns.len() > 1)
            .map(|(attribute, columns)| {
                let kept = columns.last().cloned().unwrap_or_default();
                let dropped: Vec<String> = columns[..columns.len() - 1].to_vec();
                Finding::new(
                    &self.info(),
                    attribute,
                    format!(
                        "Source `{source}` maps `{attribute}` {n} times, to {all} — the \
                         document keeps only the last, so {dropped} {is} silently ignored. Map \
                         `{attribute}` from one column.",
                        source = ctx.source,
                        n = columns.len(),
                        all = name_list(columns, 6),
                        dropped = name_list(&dropped, 6),
                        is = if dropped.len() == 1 { "is" } else { "are" },
                    ),
                    json!({
                        "source": ctx.source,
                        "attribute": attribute,
                        "columns": columns,
                        "kept": kept,
                    }),
                )
            })
            .collect()
    }
}

const P017_GOOD: &str = "Source `crm` maps `phone: Phone` and its latest delivery has a `Phone` \
                         column.";
const P017_BAD: &str = "Source `crm` maps `phone` to `Phone_Nbr`, but its latest delivery has no \
                        such column — `phone` will be empty for every row from this source.";

/// P017 — the mapping names columns the source actually sends.
pub struct MappedColumnsAreDelivered;

impl GrainRule for MappedColumnsAreDelivered {
    fn info(&self) -> RuleInfo {
        RuleInfo {
            code: Code("P017"),
            title: "every column a source mapping names is in the source's latest delivery",
            explain: "A mapping that names a column the export does not carry is not an error \
                      anywhere in the pipeline: ingest stores what arrived, standardization \
                      reads the missing column as empty, and the attribute is blank for every \
                      record from that source. The standardized profile eventually reports an \
                      empty column, one mapping away from the cause and with no source named. \
                      This rule says it at the source, against the latest delivery, naming the \
                      attribute and the column — almost always a spelling or a header that \
                      changed upstream. It warns rather than blocks because a source can \
                      legitimately stop sending a field, and the profile's own drift rules \
                      already say when it did.",
            conforming: P017_GOOD,
            violating: P017_BAD,
            severity: Severity::Warning,
            blocks: false,
        }
    }

    fn check(&self, ctx: &GrainContext<'_>) -> Vec<Finding> {
        let Some(d) = ctx.delivery else {
            return Vec::new();
        };
        ctx.mapping
            .iter()
            .filter(|(_, column)| !column.trim().is_empty() && !d.has_column(column))
            .map(|(attribute, column)| {
                Finding::new(
                    &self.info(),
                    column,
                    format!(
                        "Source `{source}` maps `{attribute}` to `{column}`, but its latest \
                         delivery has no such column — `{attribute}` will be empty for every row \
                         from this source. Check the name against the delivered header.",
                        source = ctx.source,
                    ),
                    json!({
                        "source": ctx.source,
                        "attribute": attribute,
                        "column": column,
                        "batch": d.batch,
                    }),
                )
            })
            .collect()
    }
}
