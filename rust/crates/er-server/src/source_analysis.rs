//! Analysing one source for the person mapping it (#1614): its record key,
//! change time, mapping, grain fit and cleanup, proposed and never applied.
//!
//! Two inputs reach the same analysis. A delivered source — any adapter, since
//! every delivery writes a raw profile — is read from its latest raw profile; a
//! sample profiled elsewhere (the CSV wizard profiles in the browser) arrives
//! as statistics and shapes. Either way **only statistics and value SHAPES
//! reach the model**: [`from_raw_profile`] reduces a profile's `top_values` to
//! shapes here and drops the values, and [`from_sample`] re-shapes what a
//! caller sent, so a value put in `shapes` by mistake or on purpose crosses
//! the wire as its shape.
//!
//! The call is made from er-api, inside the request, through `er-ai` — the
//! ruling of #1611 (`ai-execution.md`): a person is waiting for this answer,
//! so it is not a job. It is metered like the job's calls, one
//! `ai_usage_records` row per request.

use er_ai::source_analysis::{
    ColumnStats, GrainWarning, Outcome, SourceAnalysis, SourceProfile, shape_of,
};

use crate::ai_review::Deployment;

/// The metering purpose (`ai_usage_records.purpose`).
pub const PURPOSE: &str = "source_analysis";

/// The most columns a source may send; the rest would be a prompt nobody
/// budgeted for. The web app's assistant used the same bound.
pub const MAX_COLUMNS: usize = 80;

/// The most shapes kept per column.
pub const SHAPES_PER_COLUMN: usize = 4;

/// The longest column name accepted.
pub const NAME_MAX: usize = 200;

/// The `job_id` an interactive call is metered under: one row per request,
/// keyed apart from every job's.
#[must_use]
pub fn request_id() -> String {
    format!("request:{}", er_ids::new_v7())
}

fn ratio(part: i64, whole: i64) -> Option<f64> {
    if whole <= 0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a rate rounded to three decimals: no count it is taken from is near 2^52"
    )]
    let r = part as f64 / whole as f64;
    Some((r.clamp(0.0, 1.0) * 1000.0).round() / 1000.0)
}

/// The letters of one value: `upper`, `lower`, `mixed`, or `None` without any.
fn case_of(value: &str) -> Option<&'static str> {
    let upper = value.chars().any(char::is_uppercase);
    let lower = value.chars().any(char::is_lowercase);
    match (upper, lower) {
        (true, false) => Some("upper"),
        (false, true) => Some("lower"),
        (true, true) => Some("mixed"),
        (false, false) => None,
    }
}

/// What a column's frequent values say about cleanup, without carrying any of
/// them: their shapes, how their letters are cased, and how much of them is
/// padded with whitespace.
fn describe_values(values: &[(String, f64)]) -> (Vec<String>, Option<String>, Option<f64>) {
    let mut shapes: Vec<String> = Vec::new();
    for (value, _) in values {
        let shape = shape_of(value);
        if !shape.is_empty() && !shapes.contains(&shape) && shapes.len() < SHAPES_PER_COLUMN {
            shapes.push(shape);
        }
    }
    let cases: Vec<&str> = values.iter().filter_map(|(v, _)| case_of(v)).collect();
    let letter_case = match cases.first() {
        None => None,
        Some(first) if cases.iter().all(|c| c == first) => Some((*first).to_string()),
        Some(_) => Some("varies".to_string()),
    };
    let total: f64 = values.iter().map(|(_, share)| share).sum();
    let padded: f64 = values
        .iter()
        .filter(|(v, _)| v.trim() != v)
        .map(|(_, share)| share)
        .sum();
    let padded_share =
        (total > 0.0).then(|| ((padded / total).clamp(0.0, 1.0) * 100.0).round() / 100.0);
    (shapes, letter_case, padded_share)
}

/// A delivered source's latest raw profile as er-ai may see it.
///
/// The fill and parse rates are over POPULATED values (present and not
/// blank), because a CSV lands an empty cell as `''` rather than NULL. The
/// distinct ratio is taken from the EXACT count only — a delivery's profile
/// always has one — and the HyperLogLog estimate goes alongside as context.
#[must_use]
pub fn from_raw_profile(
    entity_type: &str,
    row_count: i64,
    columns: &[er_entities::column_profile::read::ForRunRow],
) -> SourceProfile {
    let columns = columns
        .iter()
        .take(MAX_COLUMNS)
        .map(|c| {
            let populated = (c.non_null_count - c.blank_count).max(0);
            let values: Vec<(String, f64)> = c
                .top_values
                .as_ref()
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let value = entry.get("value")?.as_str()?.to_string();
                    let share = entry
                        .get("share")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0);
                    Some((value, share))
                })
                .collect();
            let (shapes, letter_case, padded_share) = describe_values(&values);
            ColumnStats {
                name: c.column_name.chars().take(NAME_MAX).collect(),
                fill_rate: ratio(populated, c.row_count).unwrap_or(0.0),
                distinct_ratio: c.distinct_exact.and_then(|d| ratio(d, populated)),
                distinct_ratio_approx: ratio(c.distinct_approx, populated),
                shapes,
                parses_as_integer: ratio(c.cast_bigint, populated),
                parses_as_number: ratio(c.cast_double, populated),
                parses_as_date: ratio(c.cast_date, populated),
                parses_as_timestamp: ratio(c.cast_timestamp, populated),
                parses_as_boolean: ratio(c.cast_boolean, populated),
                length_avg: c.len_avg.map(|l| (l * 10.0).round() / 10.0),
                length_max: c.len_max,
                letter_case,
                padded_share,
            }
        })
        .collect();
    SourceProfile {
        entity_type: entity_type.to_string(),
        row_count,
        columns,
    }
}

fn unit(name: &str, field: &str, value: Option<f64>) -> Result<Option<f64>, String> {
    match value {
        Some(v) if !v.is_finite() || !(0.0..=1.0).contains(&v) => Err(format!(
            "column {name:?}: {field} must be a number from 0 to 1"
        )),
        other => Ok(other),
    }
}

/// A sample profiled elsewhere, checked and RE-SHAPED: a shape re-shapes to
/// itself, so an honest caller pays nothing, and a value sent as a shape
/// leaves as its shape.
///
/// # Errors
/// The sample is empty, too wide, or carries a rate outside 0–1, a duplicate
/// or overlong column name.
pub fn from_sample(
    entity_type: &str,
    row_count: i64,
    columns: Vec<ColumnStats>,
) -> Result<SourceProfile, String> {
    if columns.is_empty() {
        return Err("a sample needs at least one column".to_string());
    }
    if columns.len() > MAX_COLUMNS {
        return Err(format!("a sample has at most {MAX_COLUMNS} columns"));
    }
    if row_count < 0 {
        return Err("row_count cannot be negative".to_string());
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::with_capacity(columns.len());
    for column in columns {
        let name = column.name.trim().to_string();
        if name.is_empty() || name.chars().count() > NAME_MAX {
            return Err(format!(
                "every column needs a name of 1 to {NAME_MAX} characters"
            ));
        }
        if !seen.insert(name.clone()) {
            return Err(format!("column {name:?} appears twice"));
        }
        let fill_rate = unit(&name, "fill_rate", Some(column.fill_rate))?.unwrap_or(0.0);
        let mut shapes: Vec<String> = Vec::new();
        for shape in column.shapes.iter().map(|s| shape_of(s)) {
            if !shape.is_empty() && !shapes.contains(&shape) && shapes.len() < SHAPES_PER_COLUMN {
                shapes.push(shape);
            }
        }
        out.push(ColumnStats {
            fill_rate,
            distinct_ratio: unit(&name, "distinct_ratio", column.distinct_ratio)?,
            distinct_ratio_approx: unit(
                &name,
                "distinct_ratio_approx",
                column.distinct_ratio_approx,
            )?,
            shapes,
            parses_as_integer: unit(&name, "parses_as_integer", column.parses_as_integer)?,
            parses_as_number: unit(&name, "parses_as_number", column.parses_as_number)?,
            parses_as_date: unit(&name, "parses_as_date", column.parses_as_date)?,
            parses_as_timestamp: unit(&name, "parses_as_timestamp", column.parses_as_timestamp)?,
            parses_as_boolean: unit(&name, "parses_as_boolean", column.parses_as_boolean)?,
            length_avg: column.length_avg.filter(|l| l.is_finite() && *l >= 0.0),
            length_max: column.length_max.filter(|l| *l >= 0),
            // Both are derived from values, which a sample does not send; the
            // caller's word for them would be a value-shaped side channel.
            letter_case: None,
            padded_share: unit(&name, "padded_share", column.padded_share)?,
            name,
        });
    }
    Ok(SourceProfile {
        entity_type: entity_type.to_string(),
        row_count,
        columns: out,
    })
}

/// The measured grain warnings, from the dataset grain rules (#1612).
///
/// A delivered source's raw profile already carries P015 when its latest
/// delivery measured finer than the grain; that finding, with its numbers, is
/// the warning. Below P015's row floor, or for a sample with no delivery, the
/// same rule's column evidence — person-shaped columns in an account dataset —
/// is the warning on its own, at lower confidence.
#[must_use]
pub fn grain_warnings(
    entity_type: &str,
    profile: &SourceProfile,
    findings: &[crate::read::ProfileFinding],
) -> Vec<GrainWarning> {
    let Some(grain) = er_profile::Grain::parse(entity_type) else {
        return Vec::new();
    };
    let delivered: Vec<String> = profile.columns.iter().map(|c| c.name.clone()).collect();
    let person_columns = er_profile::finer_grain_columns(grain, &delivered);
    if let Some(p015) = findings.iter().find(|f| f.code == "P015") {
        let detail = p015.detail.as_ref();
        let mut evidence: Vec<String> = detail
            .and_then(|d| d.get("column"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .into_iter()
            .collect();
        evidence.extend(
            detail
                .and_then(|d| d.get("finer_grain_columns"))
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string),
        );
        evidence.dedup();
        let named = evidence.len() > 1;
        return vec![GrainWarning {
            code: if named {
                "finer_grain"
            } else {
                "repeating_grain"
            },
            message: p015.message.clone(),
            evidence,
            confidence: if named { 0.9 } else { 0.7 },
            basis: "profile",
        }];
    }
    if person_columns.is_empty() {
        return Vec::new();
    }
    vec![GrainWarning {
        code: "finer_grain",
        message: format!(
            "This dataset resolves to {}, but this source carries person columns ({}): it may \
             hold one row per contact, which would merge people into their {}.",
            grain.golden_record(),
            person_columns
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", "),
            grain.noun(),
        ),
        confidence: if person_columns.len() > 1 { 0.8 } else { 0.6 },
        evidence: person_columns,
        basis: "profile",
    }]
}

/// Why the model's answer is not part of a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skipped {
    /// The org switched AI off.
    Off,
    /// No key reaches er-server: neither the deployment's nor a forwarded one.
    NoKey,
    /// The deployment's provider is configured wrongly (`ER_AI_PROVIDER`
    /// unknown, or Bedrock without a region). `no_key` on the wire, which it
    /// has always meant for a reader: no model was asked.
    Unconfigured,
    /// The provider refused the deployment's access to the model (on Bedrock,
    /// no invoke permission, or no model access yet). `failed` on the wire.
    AccessRefused,
    /// The model was asked and gave nothing usable.
    Abstained(&'static str),
    /// The call itself failed.
    Failed,
}

impl Skipped {
    /// The wire status.
    #[must_use]
    pub fn status(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::NoKey | Self::Unconfigured => "no_key",
            Self::Abstained(_) => "abstained",
            Self::Failed | Self::AccessRefused => "failed",
        }
    }

    /// One sentence for the person reading the proposal.
    #[must_use]
    pub fn detail(self) -> String {
        self.detail_for("the source's statistics and column names")
    }

    /// The same sentence for any proposal, naming what it came from instead.
    #[must_use]
    pub fn detail_for(self, alone: &str) -> String {
        match self {
            Self::Off => format!(
                "AI is switched off for this organization, so this proposal comes from {alone} \
                 alone."
            ),
            Self::NoKey => format!(
                "No model key reaches the server on this deployment, so this proposal comes from \
                 {alone} alone."
            ),
            Self::Abstained(why) => format!(
                "The model gave no usable answer ({why}), so this proposal comes from {alone} \
                 alone."
            ),
            Self::Unconfigured => format!(
                "AI is not configured correctly on this deployment, so this proposal comes from \
                 {alone} alone."
            ),
            Self::AccessRefused => format!(
                "The deployment's model provider refused access to the model, so this proposal \
                 comes from {alone} alone."
            ),
            Self::Failed => format!(
                "The model could not be reached, so this proposal comes from {alone} alone."
            ),
        }
    }
}

impl Skipped {
    /// Why a call that failed left no model reading.
    #[must_use]
    pub fn after(error: &er_ai::anthropic::CallError) -> Self {
        if matches!(error, er_ai::anthropic::CallError::AccessRefused { .. }) {
            Self::AccessRefused
        } else {
            Self::Failed
        }
    }
}

/// One analysis, with what to meter.
#[derive(Debug)]
pub struct Analysed {
    pub analysis: SourceAnalysis,
    /// `None` when the model's answer is merged in.
    pub skipped: Option<Skipped>,
    /// The model asked, when one was.
    pub model: Option<String>,
    /// What to meter: `(input, output, abstained)`, when a reply arrived.
    pub usage: Option<(u64, u64, bool)>,
}

/// The statistics' proposal alone, for a reason.
#[must_use]
pub fn baseline_only(profile: &SourceProfile, grain: Vec<GrainWarning>, why: Skipped) -> Analysed {
    let mut analysis = er_ai::source_analysis::baseline(profile);
    analysis.grain = grain;
    Analysed {
        analysis,
        skipped: Some(why),
        model: None,
        usage: None,
    }
}

/// Ask the model. A failed call or an abstention still returns the baseline:
/// the person asked for a proposal and the statistics have one.
pub async fn analyse(
    deployment: &Deployment,
    model: &str,
    profile: &SourceProfile,
    grain: Vec<GrainWarning>,
) -> Analysed {
    let client = match crate::ai_review::client(deployment, model) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "building the model client failed");
            return baseline_only(profile, grain, Skipped::Failed);
        }
    };
    match er_ai::source_analysis::analyse(&client, profile, grain.clone()).await {
        Ok(Outcome::Analysed {
            analysis,
            model,
            usage,
        }) => Analysed {
            analysis,
            skipped: None,
            model: Some(model),
            usage: Some((usage.input_tokens, usage.output_tokens, false)),
        },
        Ok(Outcome::Abstained {
            baseline,
            why,
            usage,
        }) => {
            let why = match why {
                er_ai::source_analysis::Abstention::Refused { .. } => "refused",
                er_ai::source_analysis::Abstention::Truncated => "truncated",
                er_ai::source_analysis::Abstention::Unusable => "unusable",
            };
            Analysed {
                analysis: baseline,
                skipped: Some(Skipped::Abstained(why)),
                model: Some(model.to_string()),
                usage: Some((usage.input_tokens, usage.output_tokens, true)),
            }
        }
        Err(e) => {
            // The chain, never the key: `CallError` carries no request.
            tracing::warn!(error = %crate::errfmt::chain(&e), "the source-analysis call failed");
            let mut out = baseline_only(profile, grain, Skipped::after(&e));
            out.model = Some(model.to_string());
            out
        }
    }
}

/// Meter one request's call. Never fails the request: the person has their
/// answer, and a metering gap is logged rather than turned into a 500.
pub async fn meter(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
    model: &str,
    usage: (u64, u64, bool),
) {
    meter_request(client, org_id, dataset_id, PURPOSE, model, usage).await;
}

/// Meter one interactive call under `purpose`, as its own request row. Never
/// fails the request: the person has their answer, and a metering gap is
/// logged rather than turned into a 500. Shared by every AI operation that
/// runs inside a request rather than a job.
pub async fn meter_request(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
    purpose: &str,
    model: &str,
    (input, output, abstained): (u64, u64, bool),
) {
    if let Err(e) = er_entities::ai_usage_record::create::record(
        client,
        &er_ids::new_v7(),
        org_id,
        dataset_id,
        &request_id(),
        purpose,
        model,
        1,
        i64::from(abstained),
        i64::try_from(input).unwrap_or(i64::MAX),
        i64::try_from(output).unwrap_or(i64::MAX),
    )
    .await
    {
        tracing::warn!(error = %e, "metering an AI call failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequent_values_become_shapes_and_rates_never_values() {
        let values = vec![
            ("Acme.COM".to_string(), 0.5),
            (" globex.com".to_string(), 0.3),
            ("INITECH.COM".to_string(), 0.2),
        ];
        let (shapes, case, padded) = describe_values(&values);
        // A shape is of the trimmed value, so padding surfaces only as the
        // padded share — three values, one shape.
        assert_eq!(shapes, vec!["a.a".to_string()]);
        assert_eq!(case.as_deref(), Some("varies"));
        assert_eq!(padded, Some(0.3));
        for (value, _) in &values {
            assert!(!shapes.iter().any(|s| s.contains(value.trim())));
        }
    }

    fn names(entity_type: &str, columns: &[&str]) -> SourceProfile {
        SourceProfile {
            entity_type: entity_type.to_string(),
            row_count: 8,
            columns: columns
                .iter()
                .map(|n| ColumnStats {
                    name: (*n).to_string(),
                    fill_rate: 1.0,
                    ..ColumnStats::default()
                })
                .collect(),
        }
    }

    #[test]
    fn a_contacts_file_in_an_account_dataset_is_a_finer_grain() {
        let contacts = names(
            "account",
            &[
                "contact_id",
                "first_name",
                "last_name",
                "email",
                "company",
                "title",
            ],
        );
        // Below P015's row floor: the rule's column evidence alone.
        let warned = grain_warnings("account", &contacts, &[]);
        assert_eq!(warned.len(), 1);
        assert_eq!(warned[0].code, "finer_grain");
        assert_eq!(warned[0].evidence, vec!["first_name", "last_name", "title"]);
        assert!(warned[0].message.contains("one golden record per account"));
        // An accounts file raises nothing, and a person dataset has nothing
        // finer by name.
        let accounts = names("account", &["acct_ref", "nm_1", "www"]);
        assert_eq!(grain_warnings("account", &accounts, &[]), Vec::new());
        assert_eq!(grain_warnings("person", &contacts, &[]), Vec::new());

        // Measured: the P015 finding on the raw profile is the warning, with
        // its numbers.
        let p015 = crate::read::ProfileFinding {
            code: "P015".to_string(),
            severity: "warning".to_string(),
            column_name: Some("company".to_string()),
            message: "Source `contacts` looks finer than one row per account.".to_string(),
            detail: Some(serde_json::json!({
                "column": "company", "finer_grain_columns": ["first_name", "last_name"],
            })),
            blocking: false,
        };
        let measured = grain_warnings("account", &contacts, &[p015]);
        assert_eq!(measured.len(), 1);
        assert_eq!(
            measured[0].message,
            "Source `contacts` looks finer than one row per account."
        );
        assert_eq!(
            measured[0].evidence,
            vec!["company", "first_name", "last_name"]
        );
        assert!((measured[0].confidence - 0.9).abs() < 1e-9);
    }

    #[test]
    fn a_sample_is_reshaped_and_checked() {
        let column = |name: &str, shapes: &[&str]| ColumnStats {
            name: name.to_string(),
            fill_rate: 1.0,
            shapes: shapes.iter().map(|s| (*s).to_string()).collect(),
            letter_case: Some("upper".to_string()),
            ..ColumnStats::default()
        };
        let profile = from_sample(
            "account",
            10,
            vec![column(
                "email",
                &["jane.doe@acme.com", "a.a@a.a", "", "x@y.z"],
            )],
        )
        .unwrap();
        // The value left as its shape, the duplicate shape and the blank were
        // dropped, and a different structure kept.
        assert_eq!(
            profile.columns[0].shapes,
            vec!["a.a@a.a".to_string(), "a@a.a".to_string()]
        );
        assert_eq!(
            profile.columns[0].letter_case, None,
            "a caller's word is dropped"
        );

        assert!(from_sample("account", 10, vec![]).is_err());
        assert!(from_sample("account", 10, vec![column("a", &[]), column("a", &[])]).is_err());
        let mut bad = column("rate", &[]);
        bad.fill_rate = 1.5;
        assert!(from_sample("account", 10, vec![bad]).is_err());
        let mut nan = column("rate", &[]);
        nan.distinct_ratio = Some(f64::NAN);
        assert!(from_sample("account", 10, vec![nan]).is_err());
    }
}
