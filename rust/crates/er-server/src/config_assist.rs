//! The config studio's assistants on er-server (#1717): explain one rule,
//! draft a change from a sentence, propose a starting matching config.
//!
//! The prompts are `er_ai::config_assist`'s. This module is the part that
//! knows what a config is: which attributes a config's sources map, and
//! whether a drafted document is one this workspace accepts. A draft is
//! checked with `er-config` itself rather than by key-sniffing, so a model's
//! YAML that would fail at publish is refused here, with the reason.
//!
//! Nothing here creates or publishes anything. A draft or a starter comes
//! back as YAML for the caller to store as a draft version; publishing stays a
//! separate act on a diff a person has read.

use std::collections::BTreeSet;

use serde_json::Value;

/// The metering purpose of a draft or a starter.
pub const PURPOSE_AUTHOR: &str = "config_author";
/// The metering purpose of an explanation.
pub const PURPOSE_EXPLAIN: &str = "config_explain";

/// The attributes a config's sources map, the union across every source,
/// sorted: a blocking rule can key on an attribute only some sources carry.
#[must_use]
pub fn mapped_attributes(config: &er_config::Config) -> Vec<String> {
    let set: BTreeSet<String> = config
        .sources
        .values()
        .flat_map(|source| source.columns.keys().cloned())
        .collect();
    set.into_iter().collect()
}

fn yaml_mapping(yaml: &str) -> Result<serde_json::Map<String, Value>, String> {
    let value: Value =
        serde_norway::from_str(yaml).map_err(|e| format!("the yaml did not parse: {e}"))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err("the yaml is not a mapping".to_string()),
    }
}

/// What a drafted document turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub enum Drafted {
    /// A changed config that loads.
    Changed,
    /// The model returned the config unchanged — what the prompt asks it to
    /// do with an ambiguous or unexpressible request. Not an error.
    Unchanged,
}

/// Check a drafted config: it parses, it is a whole document (not a
/// fragment), it differs from the published one, and `er-config` accepts it.
///
/// # Errors
/// Why the draft is not usable, in words for the person who asked.
pub fn check_draft(drafted: &str, current: &str) -> Result<Drafted, String> {
    let map = yaml_mapping(drafted)?;
    let missing: Vec<&str> = ["tenant", "sources"]
        .into_iter()
        .filter(|key| !map.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        return Err(format!("the yaml is missing {}", missing.join(", ")));
    }
    if drafted.trim() == current.trim() {
        return Ok(Drafted::Unchanged);
    }
    er_config::load_config_str(drafted).map_err(|e| {
        format!(
            "the drafted config does not load: {}",
            crate::errfmt::chain(&e)
        )
    })?;
    Ok(Drafted::Changed)
}

/// Check a starter fragment: only the starter blocks, and comparisons only on
/// attributes the sources map — a rule naming an unmapped attribute is not an
/// error anywhere, it simply never matches. Blocking expressions are left to
/// the publish-time analyser, which resolves them properly.
///
/// # Errors
/// Why the starter is not usable.
pub fn check_starter(fragment: &str, attributes: &[String]) -> Result<(), String> {
    let map = yaml_mapping(fragment)?;
    let forbidden: Vec<&String> = map
        .keys()
        .filter(|key| !er_ai::config_assist::STARTER_BLOCKS.contains(&key.as_str()))
        .collect();
    if !forbidden.is_empty() {
        return Err(format!(
            "a starter may only propose {}; it also set {}",
            er_ai::config_assist::STARTER_BLOCKS.join(", "),
            forbidden
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let known: BTreeSet<&str> = attributes.iter().map(String::as_str).collect();
    let unknown: Vec<&String> = map
        .get("comparisons")
        .and_then(Value::as_object)
        .map(|comparisons| {
            comparisons
                .keys()
                .filter(|attribute| !known.contains(attribute.as_str()))
                .collect()
        })
        .unwrap_or_default();
    if !unknown.is_empty() {
        return Err(format!(
            "it references {}, which this dataset's sources do not map",
            unknown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(())
}

/// Replace the proposed blocks while keeping the rest of the published YAML.
pub(crate) fn overlay_starter(
    current: &str,
    fragment: &str,
) -> Result<String, serde_norway::Error> {
    let mut base: serde_norway::Mapping = serde_norway::from_str(current)?;
    let proposed: serde_norway::Mapping = serde_norway::from_str(fragment)?;
    base.extend(proposed);
    serde_norway::to_string(&base)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURRENT: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");

    #[test]
    fn a_draft_must_be_a_whole_changed_config_that_loads() {
        assert_eq!(check_draft(CURRENT, CURRENT), Ok(Drafted::Unchanged));
        let changed = CURRENT.replace("auto_merge: 0.95", "auto_merge: 0.97");
        assert_ne!(
            changed, CURRENT,
            "the fixture's threshold moved; retarget this test"
        );
        assert_eq!(check_draft(&changed, CURRENT), Ok(Drafted::Changed));
        assert!(
            check_draft("thresholds: {auto_merge: 0.9}", CURRENT)
                .unwrap_err()
                .contains("missing tenant, sources")
        );
        assert!(
            check_draft("- not a mapping", CURRENT)
                .unwrap_err()
                .contains("not a mapping")
        );
        assert!(
            check_draft("tenant: [unclosed", CURRENT)
                .unwrap_err()
                .contains("did not parse")
        );
        // A number where one belongs is not enough to break it (`auto_merge: 7` is
        // a valid weight-scale threshold); a list where a number belongs is.
        let broken = CURRENT.replace("auto_merge: 0.95", "auto_merge: [not, a, number]");
        assert!(
            check_draft(&broken, CURRENT)
                .unwrap_err()
                .contains("does not load")
        );
    }

    #[test]
    fn a_starter_proposes_only_matching_blocks_on_mapped_attributes() {
        let config = er_config::load_config_str(CURRENT).unwrap();
        let attributes = mapped_attributes(&config);
        assert!(attributes.contains(&"email".to_string()));
        assert!(check_starter(
            "blocking:\n  - { key_type: email_exact, expr: \"email\" }\ncomparisons:\n  email: { levels: [exact] }\nthresholds: { review_low: 0.6, auto_merge: 0.96 }\n",
            &attributes,
        )
        .is_ok());
        assert!(
            check_starter("sources: {}\nblocking: []\n", &attributes)
                .unwrap_err()
                .contains("also set sources")
        );
        assert!(
            check_starter(
                "comparisons:\n  shoe_size: { levels: [exact] }\n",
                &attributes
            )
            .unwrap_err()
            .contains("shoe_size")
        );
    }
}
