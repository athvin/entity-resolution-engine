//! The profile narrative (#1718): a short briefing on a profiled corpus, from
//! its statistics only.
//!
//! Ported from the web app's `profile-ai/narrate.ts`, which this retires. The
//! prompt is verbatim. What reaches the model is [`NarratableProfile`], an
//! ALLOWLIST of counts, rates, lengths and derived statistics: the profile's
//! value-bearing fields (`top_values`, `lex_min`/`lex_max`, `num_min`/`num_max`)
//! have no field here to land in, so no change to the profile can leak one.
//! Building it from a stored profile is er-server's job; this crate only knows
//! its shape.

use serde::Serialize;
use serde_json::{Value, json};

use crate::anthropic::JsonRequest;

/// Columns in one prompt: a 300-column corpus is real, its tail is not what a
/// narrative hinges on, and an unbounded list is an unbounded prompt.
pub const MAX_COLUMNS: usize = 60;
/// Candidate keys worth sending: past the first handful every row is a key
/// nobody would choose.
pub const MAX_KEYS: usize = 8;

/// One column, as the model may see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NarratableColumn {
    pub name: String,
    /// 0–1, two decimals.
    pub fill_rate: f64,
    /// Present-but-empty share, separate because ingest stores `''`.
    pub blank_rate: f64,
    /// Distinct per non-null value: ~1 is an identifier, ~0 a constant.
    pub cardinality_ratio: f64,
    /// True only when the EXACT count was computed and equals the non-null
    /// count; null when only a sketch exists.
    pub unique: Option<bool>,
    pub len_p50: Option<f64>,
    pub len_p95: Option<f64>,
    /// The best-fitting type and how often it parses.
    pub looks_like: String,
    pub type_conformance: Option<f64>,
    pub entropy_bits: Option<f64>,
    /// The top value's SHARE — never the value.
    pub top_share: Option<f64>,
}

/// One finding, with its prose (see er-server for why the prose is safe).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NarratableFinding {
    pub code: String,
    pub severity: String,
    pub column: Option<String>,
    pub message: String,
}

/// One candidate blocking key's cost.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NarratableKey {
    pub key: String,
    pub expected_pairs: f64,
    pub eliminated: f64,
    pub unreachable: f64,
}

/// What the model sees about a profiled corpus.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NarratableProfile {
    pub subject: String,
    pub row_count: i64,
    pub column_count: i64,
    pub sampled: bool,
    pub columns: Vec<NarratableColumn>,
    pub findings: Vec<NarratableFinding>,
    pub blocking: Vec<NarratableKey>,
}

/// Round to `places` decimals, as the web app did.
#[must_use]
pub fn round(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

/// The system prompt, verbatim. The last paragraph asks for an optional
/// `BLOCKING:` line, which [`parse_narrative`] splits off.
#[must_use]
pub fn system_prompt() -> String {
    [
        "You are reading a data profile for an entity-resolution product and writing a short",
        "briefing for the person who owns the data.",
        "",
        "The profile is STATISTICS ONLY. No values from the data are included, by design.",
        "Never ask for them, never speculate about what specific values are, and never invent",
        "an example value to illustrate a point.",
        "",
        "Write at most four short paragraphs, in this order:",
        "1. What this data looks like overall — size, shape, how complete it is.",
        "2. What will hurt matching, most important first. Be concrete about the cost.",
        "3. What to do about it, as specific actions on named columns.",
        "4. Which column to block on and why, if the blocking figures are present.",
        "",
        "Rules:",
        "- Every claim must trace to a number in the input. If a number is absent, say so",
        "  rather than estimating it.",
        "- `unique: null` means nobody computed the exact count — that is 'unknown', not 'no'.",
        "- `sampled: true` means every figure is an estimate; say so once if it is set.",
        "- Do not restate the findings list; the reader can already see it. Explain what it",
        "  MEANS together.",
        "- No headings, no bullet lists, no markdown. Plain prose.",
        "",
        "Then, if and only if the blocking figures support it, propose blocking rules as a",
        "final line beginning `BLOCKING:` followed by one suggestion per column, comma",
        "separated. These are drafts a person will review, not changes you are making.",
    ]
    .join("\n")
}

/// What the model is shown.
#[must_use]
pub fn user_content(profile: &NarratableProfile) -> String {
    [
        "Here is the profile as JSON. It contains no values from the data.".to_string(),
        String::new(),
        serde_json::to_string(profile).unwrap_or_default(),
    ]
    .join("\n")
}

/// The request: the narrative as one text field, so the reply is read the way
/// every other er-ai answer is.
#[must_use]
pub fn request(profile: &NarratableProfile) -> JsonRequest {
    JsonRequest {
        system: system_prompt(),
        user: user_content(profile),
        schema: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["narrative"],
            "properties": { "narrative": { "type": "string" } },
        }),
        max_tokens: 1_536,
    }
}

/// The narrative, split into prose and draft blocking suggestions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Narrative {
    /// The prose, with the BLOCKING line removed.
    pub summary: String,
    /// The model's draft blocking suggestions, if it offered any.
    pub blocking: Vec<String>,
}

/// Split the answer into prose and draft rules. `None` for an empty answer, or
/// one that was only a BLOCKING line — it answered a different question.
#[must_use]
pub fn parse_narrative(json: &Value) -> Option<Narrative> {
    let text = json.get("narrative")?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let mut prose = Vec::new();
    let mut marker = None;
    for line in text.split('\n') {
        if line.trim().to_uppercase().starts_with("BLOCKING:") {
            marker = Some(line);
            break;
        }
        prose.push(line);
    }
    let summary = prose.join("\n").trim().to_string();
    if summary.is_empty() {
        return None;
    }
    let blocking = marker
        .and_then(|line| line.split_once(':'))
        .map(|(_, rest)| {
            rest.split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(Narrative { summary, blocking })
}
