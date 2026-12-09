//! Public estimates and the values used to prerender the pricing page.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{ALLOWANCE_BUFFER_PERCENT, FREE_PLAN_RECORDS};

const MAX_ESTIMATE_RECORDS: i64 = 25_000_000;
const MAX_INPUT_RECORDS: i64 = 9_007_199_254_740_991;
const DEFAULT_RECORDS: i64 = 750_000;
const MAX_USERS: i64 = 5_000;
const MAX_COST_PER_USER_CENTS: i64 = 50_000_000;
const BASIS_POINTS: i64 = 10_000;
const WORK_HOURS_PER_YEAR: i64 = 2_080;
const CUSTOM_INCREMENT_RECORDS: i64 = 100_000;
const CUSTOM_ROUND_UP_CENTS: i64 = 25_000;
const SHOW_CUSTOM_ESTIMATE: bool = false;
const SHOW_COMPETITOR_COMPARISON: bool = false;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Term {
    Monthly,
    Yearly,
    TwoYear,
    ThreeYear,
}

const TERMS: [Term; 4] = [Term::Monthly, Term::Yearly, Term::TwoYear, Term::ThreeYear];

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Tier {
    id: &'static str,
    name: &'static str,
    max_records: i64,
    annual_cents: i64,
}

const TIERS: [Tier; 3] = [
    Tier {
        id: "standard",
        name: "Standard",
        max_records: 300_000,
        annual_cents: 187_500,
    },
    Tier {
        id: "professional",
        name: "Professional",
        max_records: 1_000_000,
        annual_cents: 450_000,
    },
    Tier {
        id: "enterprise",
        name: "Enterprise",
        max_records: 2_500_000,
        annual_cents: 750_000,
    },
];

struct CustomBand {
    from_records: i64,
    to_records: i64,
    base_cents: i64,
    per_increment_cents: i64,
}

const CUSTOM_BANDS: [CustomBand; 3] = [
    CustomBand {
        from_records: 2_500_000,
        to_records: 5_000_000,
        base_cents: 750_000,
        per_increment_cents: 12_000,
    },
    CustomBand {
        from_records: 5_000_000,
        to_records: 10_000_000,
        base_cents: 1_050_000,
        per_increment_cents: 9_000,
    },
    CustomBand {
        from_records: 10_000_000,
        to_records: MAX_ESTIMATE_RECORDS,
        base_cents: 1_500_000,
        per_increment_cents: 6_000,
    },
];

#[derive(Clone, Copy)]
struct BillingRates {
    monthly: i64,
    support: i64,
    onboarding: i64,
    min_support_cents: i64,
    min_onboarding_cents: i64,
    two_year: i64,
    three_year: i64,
}

const BILLING: BillingRates = BillingRates {
    monthly: 1_000,
    support: 1_500,
    onboarding: 1_000,
    min_support_cents: 0,
    min_onboarding_cents: 0,
    two_year: 20_000,
    three_year: 24_000,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QuoteTier {
    id: &'static str,
    name: &'static str,
    cap_records: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BillingOption {
    term: Term,
    billing: &'static str,
    months: i64,
    due_at_signup_cents: i64,
    per_year_cents: i64,
    per_month_cents: i64,
    total_cents: i64,
    onboarding_cents: i64,
    onboarding: &'static str,
    support: &'static str,
    savings_pct: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompetitorComparison {
    competitor_cents: i64,
    difference_pct: i64,
}

#[derive(Serialize)]
#[serde(
    tag = "status",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum Quote {
    Free {
        records: i64,
        cap_records: i64,
        selected: Term,
    },
    ContactUs {
        records: i64,
        selected: Term,
    },
    ContactSales {
        records: i64,
        selected: Term,
    },
    Priced {
        records: i64,
        tier: QuoteTier,
        estimate: bool,
        annual_list_cents: i64,
        selected: Term,
        options: BTreeMap<Term, BillingOption>,
        cheapest: Term,
        competitor: Option<CompetitorComparison>,
    },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuoteInput {
    records: i64,
    term: Term,
    support: bool,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavingsInput {
    users: i64,
    cost_per_user_cents: i64,
    time_lost_bp: i64,
    duplicate_share_bp: i64,
    duplicate_rate_bp: i64,
    resolved_bp: i64,
}

const SAVINGS_DEFAULTS: SavingsInput = SavingsInput {
    users: 25,
    cost_per_user_cents: 10_000_000,
    time_lost_bp: 1_000,
    duplicate_share_bp: 4_000,
    duplicate_rate_bp: 1_000,
    resolved_bp: 8_000,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Savings {
    time_lost_cents: i64,
    duplicate_cost_cents: i64,
    recovered_cents: i64,
    hours_recovered: i64,
    duplicate_records: Option<i64>,
    resolved_records: Option<i64>,
    net_cents: Option<i64>,
    roi_pct: Option<i64>,
    payback_tenths: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EstimateInput {
    quote: Option<QuoteInput>,
    savings: Option<SavingsInput>,
}

#[derive(Serialize)]
pub(crate) struct Estimate {
    quote: Option<Quote>,
    savings: Option<Savings>,
}

// The split keeps rate multiplication in range even when records is a
// JavaScript safe integer rather than a count covered by a listed price.
fn apply_rate(value: i64, rate: i64) -> i64 {
    (value / BASIS_POINTS) * rate
        + ((value % BASIS_POINTS) * rate + BASIS_POINTS / 2) / BASIS_POINTS
}

fn round_ratio(numerator: i64, denominator: i64) -> i64 {
    (2 * numerator + denominator).div_euclid(2 * denominator)
}

fn ceil_ratio(numerator: i64, denominator: i64) -> i64 {
    (numerator + denominator - 1) / denominator
}

fn custom_price(records: i64) -> Option<i64> {
    let band = CUSTOM_BANDS
        .iter()
        .find(|b| records > b.from_records && records <= b.to_records)?;
    let increments = ceil_ratio(records - band.from_records, CUSTOM_INCREMENT_RECORDS);
    let unrounded = band.base_cents + increments * band.per_increment_cents;
    Some(ceil_ratio(unrounded, CUSTOM_ROUND_UP_CENTS) * CUSTOM_ROUND_UP_CENTS)
}

fn competitor_price(records: i64) -> i64 {
    match records {
        ..=300_000 => 250_000,
        300_001..=1_000_000 => 600_000 + ceil_ratio(records - 300_000, 100_000) * 10_000,
        _ => 1_000_000 + ceil_ratio(records - 300_000, 100_000) * 10_000,
    }
}

fn billing_options(
    annual: i64,
    support: bool,
    rates: BillingRates,
) -> BTreeMap<Term, BillingOption> {
    let with_support = |subscription| {
        if support {
            subscription + apply_rate(subscription, rates.support).max(rates.min_support_cents)
        } else {
            subscription
        }
    };
    let support_state = if support { "added" } else { "not-added" };
    let month = with_support(apply_rate(annual, rates.monthly));
    let yearly_monthly_cost = month * 12;
    let onboarding = apply_rate(annual, rates.onboarding).max(rates.min_onboarding_cents);

    let monthly = BillingOption {
        term: Term::Monthly,
        billing: "monthly",
        months: 12,
        due_at_signup_cents: month + onboarding,
        per_year_cents: yearly_monthly_cost,
        per_month_cents: month,
        total_cents: yearly_monthly_cost + onboarding,
        onboarding_cents: onboarding,
        onboarding: "charged",
        support: support_state,
        savings_pct: 0,
    };
    let upfront = |term, years, total, support| {
        let per_year = round_ratio(total, years);
        BillingOption {
            term,
            billing: "upfront",
            months: years * 12,
            due_at_signup_cents: total,
            per_year_cents: per_year,
            per_month_cents: round_ratio(total, years * 12),
            total_cents: total,
            onboarding_cents: 0,
            onboarding: "free",
            support,
            savings_pct: round_ratio((yearly_monthly_cost - per_year) * 100, yearly_monthly_cost),
        }
    };
    BTreeMap::from([
        (Term::Monthly, monthly),
        (
            Term::Yearly,
            upfront(Term::Yearly, 1, with_support(annual), support_state),
        ),
        (
            Term::TwoYear,
            upfront(
                Term::TwoYear,
                2,
                apply_rate(annual, rates.two_year),
                "included",
            ),
        ),
        (
            Term::ThreeYear,
            upfront(
                Term::ThreeYear,
                3,
                apply_rate(annual, rates.three_year),
                "included",
            ),
        ),
    ])
}

fn quote(input: QuoteInput, show_custom: bool, show_competitor: bool) -> Quote {
    let QuoteInput {
        records,
        term: selected,
        support,
    } = input;
    if records <= FREE_PLAN_RECORDS {
        return Quote::Free {
            records,
            cap_records: FREE_PLAN_RECORDS,
            selected,
        };
    }
    if records > MAX_ESTIMATE_RECORDS {
        return Quote::ContactSales { records, selected };
    }

    let tier = TIERS.iter().find(|tier| records <= tier.max_records);
    let (tier, annual_list_cents) = if let Some(tier) = tier {
        (
            QuoteTier {
                id: tier.id,
                name: tier.name,
                cap_records: Some(tier.max_records),
            },
            tier.annual_cents,
        )
    } else if let Some(cents) = show_custom.then(|| custom_price(records)).flatten() {
        (
            QuoteTier {
                id: "custom",
                name: "Custom",
                cap_records: None,
            },
            cents,
        )
    } else {
        return Quote::ContactUs { records, selected };
    };

    let options = billing_options(annual_list_cents, support, BILLING);
    let cheapest = options
        .iter()
        .min_by_key(|(_, option)| option.per_year_cents)
        .map_or(Term::Monthly, |(term, _)| *term);
    let competitor = show_competitor.then(|| {
        let competitor_cents = competitor_price(records);
        CompetitorComparison {
            competitor_cents,
            difference_pct: round_ratio(
                (annual_list_cents - competitor_cents) * 100,
                competitor_cents,
            ),
        }
    });
    Quote::Priced {
        records,
        estimate: tier.cap_records.is_none(),
        tier,
        annual_list_cents,
        selected,
        options,
        cheapest,
        competitor,
    }
}

fn calculate_savings(
    input: SavingsInput,
    records: Option<i64>,
    annual_cost: Option<i64>,
) -> Savings {
    let time_lost_cents = apply_rate(input.users * input.cost_per_user_cents, input.time_lost_bp);
    let duplicate_cost_cents = apply_rate(time_lost_cents, input.duplicate_share_bp);
    let recovered_cents = apply_rate(duplicate_cost_cents, input.resolved_bp);
    let hours_recovered = round_ratio(
        recovered_cents * WORK_HOURS_PER_YEAR,
        input.cost_per_user_cents,
    );
    let duplicate_records = records.map(|count| apply_rate(count, input.duplicate_rate_bp));
    let resolved_records = duplicate_records.map(|count| apply_rate(count, input.resolved_bp));
    Savings {
        time_lost_cents,
        duplicate_cost_cents,
        recovered_cents,
        hours_recovered,
        duplicate_records,
        resolved_records,
        net_cents: annual_cost.map(|cost| recovered_cents - cost),
        roi_pct: annual_cost.map(|cost| round_ratio((recovered_cents - cost) * 100, cost)),
        payback_tenths: annual_cost
            .filter(|_| recovered_cents > 0)
            .map(|cost| ceil_ratio(cost * 120, recovered_cents)),
    }
}

fn annual_cost(quote: &Quote) -> Option<i64> {
    match quote {
        Quote::Priced {
            options, selected, ..
        } => Some(options[selected].per_year_cents),
        _ => None,
    }
}

pub(crate) fn estimate(input: EstimateInput) -> Result<Estimate, &'static str> {
    let records = input.quote.map(|quote| quote.records);
    if records.is_some_and(|records| !(1..=MAX_INPUT_RECORDS).contains(&records)) {
        return Err("records must be a positive safe integer");
    }

    let quote = input
        .quote
        .map(|input| quote(input, SHOW_CUSTOM_ESTIMATE, SHOW_COMPETITOR_COMPARISON));
    let savings = if let Some(values) = input.savings {
        if !(1..=MAX_USERS).contains(&values.users)
            || !(100..=MAX_COST_PER_USER_CENTS).contains(&values.cost_per_user_cents)
            || [
                values.time_lost_bp,
                values.duplicate_share_bp,
                values.duplicate_rate_bp,
                values.resolved_bp,
            ]
            .into_iter()
            .any(|rate| !(0..=BASIS_POINTS).contains(&rate))
        {
            return Err("savings inputs are outside the supported range");
        }
        Some(calculate_savings(
            values,
            records,
            quote.as_ref().and_then(annual_cost),
        ))
    } else {
        None
    };
    Ok(Estimate { quote, savings })
}

/// Values that ship with the static page so the first render can show the
/// default estimate and reference prices without a network request.
#[must_use]
pub fn published_reference() -> Value {
    let examples = [
        ("Free", FREE_PLAN_RECORDS),
        ("Standard", TIERS[0].max_records),
        ("Professional", TIERS[1].max_records),
        ("Enterprise", TIERS[2].max_records),
        ("5M records", 5_000_000),
        ("10M records", 10_000_000),
        ("25M records", MAX_ESTIMATE_RECORDS),
    ];
    let examples: Vec<_> = examples.into_iter().map(|(label, records)| {
        let price = |support| {
            quote(QuoteInput { records, term: Term::Yearly, support }, SHOW_CUSTOM_ESTIMATE, SHOW_COMPETITOR_COMPARISON)
        };
        json!({ "label": label, "records": records, "base": price(false), "supported": price(true) })
    }).collect();
    let default_quote = quote(
        QuoteInput {
            records: DEFAULT_RECORDS,
            term: Term::Yearly,
            support: false,
        },
        SHOW_CUSTOM_ESTIMATE,
        SHOW_COMPETITOR_COMPARISON,
    );
    let default_savings = calculate_savings(
        SAVINGS_DEFAULTS,
        Some(DEFAULT_RECORDS),
        annual_cost(&default_quote),
    );
    json!({
        "currency": "USD",
        "freePlanRecords": FREE_PLAN_RECORDS,
        "tiers": TIERS,
        "terms": TERMS,
        "maxEstimateRecords": MAX_ESTIMATE_RECORDS,
        "softBufferBp": ALLOWANCE_BUFFER_PERCENT * 100,
        "supportRateBp": BILLING.support,
        "defaultRecords": DEFAULT_RECORDS,
        "exampleQuotes": examples,
        "defaultQuote": default_quote,
        "homeQuote": quote(
            QuoteInput { records: 100_000, term: Term::Yearly, support: false },
            SHOW_CUSTOM_ESTIMATE, SHOW_COMPETITOR_COMPARISON,
        ),
        "defaultSavings": default_savings,
        "savingsInputs": SAVINGS_DEFAULTS,
        "maxUsers": MAX_USERS,
        "maxCostPerUserCents": MAX_COST_PER_USER_CENTS,
        "workHoursPerYear": WORK_HOURS_PER_YEAR,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn estimate_for(records: i64, support: bool) -> Value {
        let estimate = estimate(EstimateInput {
            quote: Some(QuoteInput {
                records,
                term: Term::Yearly,
                support,
            }),
            savings: Some(SAVINGS_DEFAULTS),
        })
        .expect("valid pricing input");
        serde_json::to_value(estimate).expect("estimate serializes")
    }

    #[test]
    fn inclusive_tiers_and_default_flags_match_the_public_examples() {
        for (records, status, tier) in [
            (1, "free", None),
            (FREE_PLAN_RECORDS, "free", None),
            (FREE_PLAN_RECORDS + 1, "priced", Some("standard")),
            (300_000, "priced", Some("standard")),
            (300_001, "priced", Some("professional")),
            (1_000_000, "priced", Some("professional")),
            (1_000_001, "priced", Some("enterprise")),
            (2_500_000, "priced", Some("enterprise")),
            (2_500_001, "contact-us", None),
            (25_000_000, "contact-us", None),
            (25_000_001, "contact-sales", None),
        ] {
            let estimate = estimate_for(records, false);
            assert_eq!(estimate["quote"]["status"], status, "{records}");
            assert_eq!(estimate["quote"]["tier"]["id"].as_str(), tier, "{records}");
            assert!(estimate["quote"]["competitor"].is_null());
        }
    }

    #[test]
    fn professional_prices_and_cent_rounding_match_the_public_examples() {
        let base = estimate_for(1_000_000, false);
        let base_options = &base["quote"]["options"];
        assert_eq!(base_options["monthly"]["perMonthCents"], 45_000);
        assert_eq!(base_options["monthly"]["dueAtSignupCents"], 90_000);
        assert_eq!(base_options["yearly"]["savingsPct"], 17);
        assert_eq!(base_options["twoYear"]["totalCents"], 900_000);
        assert_eq!(base_options["threeYear"]["perYearCents"], 360_000);
        assert_eq!(base["quote"]["cheapest"], "threeYear");
        let supported = estimate_for(1_000_000, true);
        assert_eq!(
            supported["quote"]["options"]["monthly"]["dueAtSignupCents"],
            96_750
        );
        assert_eq!(supported["quote"]["options"]["threeYear"]["savingsPct"], 42);
        let standard = estimate_for(201, true);
        assert_eq!(
            standard["quote"]["options"]["monthly"]["perMonthCents"],
            21_563
        );
        assert_eq!(
            standard["quote"]["options"]["yearly"]["perMonthCents"],
            17_969
        );
    }

    #[test]
    fn minimum_fees_and_included_support_apply_to_the_correct_terms() {
        let rates = BillingRates {
            min_support_cents: 100_000,
            min_onboarding_cents: 200_000,
            ..BILLING
        };
        let options = billing_options(450_000, true, rates);
        assert_eq!(options[&Term::Monthly].due_at_signup_cents, 345_000);
        assert_eq!(options[&Term::Yearly].per_year_cents, 550_000);
        for term in [Term::TwoYear, Term::ThreeYear] {
            assert_eq!(options[&term].support, "included");
            assert_eq!(options[&term].onboarding_cents, 0);
        }
    }

    #[test]
    fn custom_and_comparison_flags_retain_their_estimate_rules() {
        for (records, cents) in [
            (2_500_001, 775_000),
            (5_000_000, 1_050_000),
            (7_000_000, 1_250_000),
            (12_500_000, 1_650_000),
            (MAX_ESTIMATE_RECORDS, 2_400_000),
        ] {
            assert_eq!(custom_price(records), Some(cents));
            let input = QuoteInput {
                records,
                term: Term::Yearly,
                support: false,
            };
            assert!(
                matches!(quote(input, true, false), Quote::Priced { estimate: true, annual_list_cents, .. } if annual_list_cents == cents)
            );
        }
        let result = quote(
            QuoteInput {
                records: 1_000_000,
                term: Term::Yearly,
                support: false,
            },
            false,
            true,
        );
        let value = serde_json::to_value(result).expect("quote serializes");
        assert_eq!(
            value["competitor"],
            json!({ "competitorCents": 670_000, "differencePct": -33 })
        );
    }

    #[test]
    fn static_defaults_match_the_estimate_and_savings_examples() {
        let data = published_reference();
        let checked_in = include_str!("../../../../frontend/src/lib/pricing/reference.json");
        assert_eq!(
            format!(
                "{}\n",
                serde_json::to_string_pretty(&data).expect("reference serializes")
            ),
            checked_in,
            "regenerate reference.json with er-server public-pricing"
        );
        let estimate = estimate_for(DEFAULT_RECORDS, false);
        assert_eq!(data["freePlanRecords"], FREE_PLAN_RECORDS);
        assert_eq!(data["defaultQuote"], estimate["quote"]);
        assert_eq!(data["defaultSavings"], estimate["savings"]);
        assert_eq!(
            estimate["savings"],
            json!({
                "timeLostCents": 25_000_000, "duplicateCostCents": 10_000_000,
                "recoveredCents": 8_000_000, "hoursRecovered": 1_664,
                "duplicateRecords": 75_000, "resolvedRecords": 60_000,
                "netCents": 7_550_000, "roiPct": 1_678, "paybackTenths": 7,
            })
        );
        let loss = calculate_savings(
            SavingsInput {
                users: 1,
                time_lost_bp: 100,
                ..SAVINGS_DEFAULTS
            },
            Some(DEFAULT_RECORDS),
            Some(450_000),
        );
        assert_eq!(loss.roi_pct, Some(-93));
        assert_eq!(loss.payback_tenths, Some(1_688));
        assert!(estimate_for(FREE_PLAN_RECORDS, false)["savings"]["netCents"].is_null());
    }

    #[test]
    fn rejects_invalid_figures_and_preserves_record_counts_at_the_input_limit() {
        for unrelated in ["systems", "connectors", "users", "workspaces", "orgs"] {
            let mut quote = json!({ "records": 201, "term": "yearly", "support": false });
            quote[unrelated] = json!(5);
            assert!(serde_json::from_value::<EstimateInput>(json!({ "quote": quote })).is_err());
        }
        for records in [0, -1, MAX_INPUT_RECORDS + 1] {
            let input = QuoteInput {
                records,
                term: Term::Yearly,
                support: false,
            };
            assert!(
                estimate(EstimateInput {
                    quote: Some(input),
                    savings: None
                })
                .is_err()
            );
        }
        let maximum = SavingsInput {
            users: MAX_USERS,
            cost_per_user_cents: MAX_COST_PER_USER_CENTS,
            time_lost_bp: 10_000,
            duplicate_share_bp: 10_000,
            duplicate_rate_bp: 10_000,
            resolved_bp: 10_000,
        };
        let input = QuoteInput {
            records: MAX_INPUT_RECORDS,
            term: Term::Yearly,
            support: false,
        };
        let result = estimate(EstimateInput {
            quote: Some(input),
            savings: Some(maximum),
        })
        .expect("input limits are supported");
        let savings = result.savings.expect("savings are present");
        assert_eq!(savings.recovered_cents, MAX_USERS * MAX_COST_PER_USER_CENTS);
        assert_eq!(savings.hours_recovered, MAX_USERS * WORK_HOURS_PER_YEAR);
        assert_eq!(savings.resolved_records, Some(MAX_INPUT_RECORDS));
        let too_large = SavingsInput {
            users: MAX_USERS + 1,
            ..maximum
        };
        assert!(
            estimate(EstimateInput {
                quote: None,
                savings: Some(too_large)
            })
            .is_err()
        );
    }
}
