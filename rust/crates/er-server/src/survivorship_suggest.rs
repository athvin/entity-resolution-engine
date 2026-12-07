//! Suggesting survivorship (#1617): a rule chain per golden attribute and a
//! source trust order, from each source's field statistics.
//!
//! The statistics are `er_cli::survivorship_stats`' counts at one snapshot,
//! turned into rates here; the suggestion is `er_ai::survivorship`'s. Like
//! source analysis it runs inside the request on er-api — a person is waiting
//! in the survivorship editor — and is metered one `ai_usage_records` row per
//! request. **Only statistics reach the model**: the counts carry no value,
//! and nothing in [`profile`] could.
//!
//! The answer is shaped to be applied to a draft and handed to
//! `POST …/survivorship/preview` (#1616): chains as the config writes them
//! (without the terminal tiebreak, which the loader appends), and ranks as
//! each source's `priority_rank`.

use std::collections::BTreeMap;

use er_ai::survivorship::{
    AttributeContest, AttributeStats, Outcome, SourceSummary, SurvivorshipProfile,
    SurvivorshipSuggestion,
};
use er_cli::survivorship_stats::SurvivorshipStats;

use crate::ai_review::Deployment;
use crate::source_analysis::Skipped;

/// The metering purpose (`ai_usage_records.purpose`).
pub const PURPOSE: &str = "survivorship_suggest";

/// What a proposal made without the model came from, for `Skipped`.
pub const ALONE: &str = "the sources' statistics";

fn rate(part: i64, whole: i64) -> Option<f64> {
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

/// The model's input: the dataset's sources and chains as configured, and the
/// statistics as rates.
#[must_use]
pub fn profile(
    config: &er_config::Config,
    account: bool,
    stats: &SurvivorshipStats,
) -> SurvivorshipProfile {
    let mut records: BTreeMap<&str, i64> = BTreeMap::new();
    for s in &stats.per_source {
        let entry = records.entry(s.source.as_str()).or_default();
        *entry = (*entry).max(s.records);
    }
    let sources = config
        .sources
        .iter()
        .map(|(name, spec)| SourceSummary {
            name: name.clone(),
            priority_rank: Some(spec.priority_rank),
            records: records.get(name.as_str()).copied().unwrap_or(0),
        })
        .collect();
    let current = stats
        .contests
        .iter()
        .map(|c| {
            let chain = config
                .survivorship
                .get(&c.attribute)
                .map(|chain| {
                    chain
                        .iter()
                        .filter(|r| r.as_str() != er_config::TERMINAL_SURVIVORSHIP_RULE)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            (c.attribute.clone(), chain)
        })
        .collect();
    SurvivorshipProfile {
        entity_type: if account { "account" } else { "person" }.to_string(),
        sources,
        current,
        contests: stats
            .contests
            .iter()
            .map(|c| AttributeContest {
                attribute: c.attribute.clone(),
                contested_entities: c.contested_entities,
                newest_agrees: rate(c.newest_is_majority, c.with_majority),
            })
            .collect(),
        stats: stats
            .per_source
            .iter()
            .map(|s| AttributeStats {
                attribute: s.attribute.clone(),
                source: s.source.clone(),
                records: s.records,
                fill_rate: rate(s.filled, s.records).unwrap_or(0.0),
                valid_rate: s.valid.and_then(|v| rate(v, s.filled)),
                shared_entities: s.shared_entities,
                agreement: rate(s.agreeing_entities, s.shared_entities),
            })
            .collect(),
    }
}

/// One suggestion, with what to meter.
#[derive(Debug)]
pub struct Suggested {
    pub suggestion: SurvivorshipSuggestion,
    /// `None` when the model's answer is merged in.
    pub skipped: Option<Skipped>,
    pub model: Option<String>,
    /// `(input, output, abstained)`, when a reply arrived.
    pub usage: Option<(u64, u64, bool)>,
}

/// The statistics' suggestion alone, for a reason.
#[must_use]
pub fn baseline_only(profile: &SurvivorshipProfile, why: Skipped) -> Suggested {
    Suggested {
        suggestion: er_ai::survivorship::baseline(profile),
        skipped: Some(why),
        model: None,
        usage: None,
    }
}

/// Ask the model. A failed call or an abstention still returns the baseline.
pub async fn suggest(
    deployment: &Deployment,
    model: &str,
    profile: &SurvivorshipProfile,
) -> Suggested {
    let client = match crate::ai_review::client(deployment, model) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "building the model client failed");
            return baseline_only(profile, Skipped::Failed);
        }
    };
    match er_ai::survivorship::suggest(&client, profile).await {
        Ok(Outcome::Suggested {
            suggestion,
            model,
            usage,
        }) => Suggested {
            suggestion,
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
                er_ai::survivorship::Abstention::Refused { .. } => "refused",
                er_ai::survivorship::Abstention::Truncated => "truncated",
                er_ai::survivorship::Abstention::Unusable => "unusable",
            };
            Suggested {
                suggestion: baseline,
                skipped: Some(Skipped::Abstained(why)),
                model: Some(model.to_string()),
                usage: Some((usage.input_tokens, usage.output_tokens, true)),
            }
        }
        Err(e) => {
            tracing::warn!(error = %crate::errfmt::chain(&e), "the survivorship call failed");
            let mut out = baseline_only(profile, Skipped::after(&e));
            out.model = Some(model.to_string());
            out
        }
    }
}

/// Meter one request's call; a metering gap is logged, never a 500.
pub async fn meter(
    client: &tokio_postgres::Client,
    org_id: &str,
    dataset_id: &str,
    model: &str,
    (input, output, abstained): (u64, u64, bool),
) {
    if let Err(e) = er_entities::ai_usage_record::create::record(
        client,
        &er_ids::new_v7(),
        org_id,
        dataset_id,
        &crate::source_analysis::request_id(),
        PURPOSE,
        model,
        1,
        i64::from(abstained),
        i64::try_from(input).unwrap_or(i64::MAX),
        i64::try_from(output).unwrap_or(i64::MAX),
    )
    .await
    {
        tracing::warn!(error = %e, "metering a survivorship suggestion failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use er_cli::survivorship_stats::{AttributeContestCounts, SourceAttributeCounts};

    #[test]
    fn counts_become_rates_and_chains_lose_the_terminal_tiebreak() {
        let yaml = include_str!("../../er-cli/tests/fixtures/test.yaml");
        let config = er_config::load_config_str(yaml).unwrap();
        let stats = SurvivorshipStats {
            snapshot: 7,
            per_source: vec![SourceAttributeCounts {
                attribute: "email".to_string(),
                source: "crm".to_string(),
                records: 10,
                filled: 8,
                valid: Some(6),
                shared_entities: 4,
                agreeing_entities: 1,
            }],
            contests: vec![AttributeContestCounts {
                attribute: "email".to_string(),
                contested_entities: 5,
                with_majority: 4,
                newest_is_majority: 3,
            }],
        };
        let p = profile(&config, false, &stats);
        let s = &p.stats[0];
        assert_eq!(
            (s.fill_rate, s.valid_rate, s.agreement),
            (0.8, Some(0.75), Some(0.25))
        );
        assert_eq!(p.contests[0].newest_agrees, Some(0.75));
        let chain = &p.current["email"];
        assert_ne!(chain, &Vec::<String>::new());
        assert!(
            !chain
                .iter()
                .any(|r| r == er_config::TERMINAL_SURVIVORSHIP_RULE)
        );
        assert_eq!(p.sources.len(), config.sources.len());
        assert_eq!(p.entity_type, "person");
    }
}
