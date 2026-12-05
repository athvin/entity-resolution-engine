//! Dataset bindings (#1605): a connection attached to one dataset, in one
//! direction, on its own cadence.
//!
//! A SOURCE binding (ingress) feeds one config source: what to read and how
//! often. A DESTINATION binding (egress) names which results leave, in what
//! format, when and where. What is validated here is the shape a binding must
//! have before it is saved — against the published config and the
//! connection — so that a saved binding is one the machinery acting on it
//! (the `extract` schedule, S3 ingress #1606, result delivery #1607) can run
//! without discovering, on a cron, that it never could.

use serde_json::{Value, json};

use crate::connections::Provider;

/// The result kinds a destination can deliver.
pub const RESULT_KINDS: [&str; 4] = ["golden", "duplicates", "lineage", "entity_events"];

/// The file formats a destination can deliver in — the export artifact's.
pub const FORMATS: [&str; 3] = ["csv", "jsonl", "parquet"];

/// The placeholders a destination's path template may use.
pub const PATH_PLACEHOLDERS: [&str; 6] =
    ["dataset", "kind", "run_id", "snapshot", "date", "format"];

/// The template a destination gets when it names none: one directory per run,
/// one file per result kind, so no two deliveries can land on the same key.
pub const DEFAULT_PATH_TEMPLATE: &str = "{dataset}/{run_id}/{kind}.{format}";

/// The S3 key pattern a source gets when it names none: the convention the
/// operator-configured poller already reads, one directory per source.
pub const DEFAULT_KEY_PATTERN: &str = "{source}/*.csv";

/// The trigger meaning "after each successful run".
pub const AFTER_RUN: &str = "after_run";

/// The cadence meaning "poll on every dispatcher tick" (object storage only).
pub const CONTINUOUS: &str = "continuous";

fn valid_cron(s: &str) -> bool {
    crate::cron::Cron::parse(s).is_ok()
}

/// A source binding's cadence: `continuous`, or a 5-field cron. A Salesforce
/// source needs a cron, because each pull is an `extract` job; polling every
/// tick is what object storage does.
///
/// # Errors
/// Neither `continuous` nor a cron the scheduler can run, or `continuous` on a
/// provider that cannot poll.
pub fn cadence(provider: Provider, raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw == CONTINUOUS {
        return match provider {
            Provider::S3 => Ok(raw.to_string()),
            Provider::Salesforce => Err(
                "a salesforce source needs a cron cadence (each pull is an extract job); \
                 `continuous` polling is for object storage"
                    .to_string(),
            ),
        };
    }
    if valid_cron(raw) {
        Ok(raw.to_string())
    } else {
        Err(format!(
            "cadence {raw:?} is neither `continuous` nor a 5-field cron expression"
        ))
    }
}

/// A destination's trigger: `after_run`, or a 5-field cron.
///
/// # Errors
/// Neither.
pub fn trigger(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw == AFTER_RUN || valid_cron(raw) {
        Ok(raw.to_string())
    } else {
        Err(format!(
            "trigger {raw:?} is neither `after_run` nor a 5-field cron expression"
        ))
    }
}

/// A destination's result kinds, canonically ordered.
///
/// # Errors
/// Empty, an unknown kind, or a repeat.
pub fn result_kinds(requested: &[String]) -> Result<Vec<String>, String> {
    if requested.is_empty() {
        return Err(format!(
            "result_kinds names at least one of {}",
            RESULT_KINDS.join(", ")
        ));
    }
    for (i, kind) in requested.iter().enumerate() {
        if !RESULT_KINDS.contains(&kind.as_str()) {
            return Err(format!(
                "unknown result kind {kind:?}; a destination delivers {}",
                RESULT_KINDS.join(", ")
            ));
        }
        if requested[..i].contains(kind) {
            return Err(format!("result kind {kind:?} is listed twice"));
        }
    }
    Ok(RESULT_KINDS
        .iter()
        .filter(|k| requested.iter().any(|r| r == *k))
        .map(|k| (*k).to_string())
        .collect())
}

/// A destination's format.
///
/// # Errors
/// Not one of [`FORMATS`].
pub fn format(raw: &str) -> Result<String, String> {
    if FORMATS.contains(&raw) {
        Ok(raw.to_string())
    } else {
        Err(format!(
            "format {raw:?} is not one of {}",
            FORMATS.join(", ")
        ))
    }
}

/// Whether every kind can be delivered in `format`: a duplicate group's member
/// list does not flatten into CSV cells, so the export writer refuses that one
/// pairing (#1607). Refused when the destination is saved rather than
/// discovered by its first delivery.
///
/// # Errors
/// Duplicates as CSV.
pub fn kinds_in_format(kinds: &[String], format: &str) -> Result<(), String> {
    if format == "csv" && kinds.iter().any(|k| k == "duplicates") {
        return Err(
            "duplicates are delivered as jsonl or parquet: a group's member list does not \
             flatten into CSV; choose another format, or deliver duplicates to their own \
             destination"
                .to_string(),
        );
    }
    Ok(())
}

/// The `{name}` placeholders in a template, or why it is malformed.
fn placeholders(template: &str) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return Err(format!("{template:?} has an unclosed '{{'"));
        };
        let name = &after[..close];
        if name.contains('{') {
            return Err(format!("{template:?} has an unclosed '{{'"));
        }
        found.push(name.to_string());
        rest = &after[close + 1..];
    }
    if rest.contains('}') {
        return Err(format!("{template:?} has an unopened '}}'"));
    }
    Ok(found)
}

/// A key or path that stays under the connection's prefix: relative, no
/// `..` segment, no empty segment, no control characters.
fn relative_key(template: &str, what: &str) -> Result<(), String> {
    if template.is_empty() || template.len() > 512 {
        return Err(format!("{what} must be 1-512 characters"));
    }
    if template.starts_with('/')
        || template.split('/').any(|seg| seg.is_empty() || seg == "..")
        || template.chars().any(char::is_control)
    {
        return Err(format!(
            "{what} {template:?} must be a relative key under the connection's prefix, \
             with no empty or '..' segment"
        ));
    }
    Ok(())
}

/// A destination's path template. It must name `{run_id}`, so two runs can
/// never write the same key, and `{kind}` when more than one result kind is
/// delivered, so two kinds of one run cannot either.
///
/// # Errors
/// Not a relative key, an unknown placeholder, or a template that would let
/// two deliveries collide.
pub fn path_template(template: &str, kinds: &[String]) -> Result<String, String> {
    relative_key(template, "path_template")?;
    let used = placeholders(template)?;
    if let Some(unknown) = used
        .iter()
        .find(|p| !PATH_PLACEHOLDERS.contains(&p.as_str()))
    {
        return Err(format!(
            "path_template placeholder {{{unknown}}} is not one of {}",
            PATH_PLACEHOLDERS
                .iter()
                .map(|p| format!("{{{p}}}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !used.iter().any(|p| p == "run_id") {
        return Err(
            "path_template must contain {run_id}: without it a later run overwrites an \
             earlier run's delivery"
                .to_string(),
        );
    }
    if kinds.len() > 1 && !used.iter().any(|p| p == "kind") {
        return Err(
            "path_template must contain {kind} when more than one result kind is delivered"
                .to_string(),
        );
    }
    Ok(template.to_string())
}

/// What an S3 source reads: a key pattern under the connection's prefix,
/// with `{source}` and `*` (within one segment).
///
/// # Errors
/// Unknown keys, or a pattern that is not a relative key.
pub fn s3_read_spec(raw: Option<&Value>, source: &str) -> Result<Value, String> {
    let pattern = match raw {
        None | Some(Value::Null) => DEFAULT_KEY_PATTERN.to_string(),
        Some(Value::Object(obj)) => {
            if let Some(unknown) = obj.keys().find(|k| k.as_str() != "key_pattern") {
                return Err(format!(
                    "unknown s3 read setting {unknown:?}; an s3 source takes key_pattern"
                ));
            }
            match obj.get("key_pattern") {
                None | Some(Value::Null) => DEFAULT_KEY_PATTERN.to_string(),
                Some(Value::String(s)) => s.trim().to_string(),
                Some(_) => return Err("read.key_pattern must be a string".to_string()),
            }
        }
        Some(_) => return Err("read must be an object".to_string()),
    };
    relative_key(&pattern, "read.key_pattern")?;
    if let Some(unknown) = placeholders(&pattern)?
        .iter()
        .find(|p| p.as_str() != "source")
    {
        return Err(format!(
            "read.key_pattern placeholder {{{unknown}}} is not {{source}}"
        ));
    }
    // The shape the poller reads (#1606): an optional directory, then the
    // source's own directory, then its CSVs. That is the operator-configured
    // layout the poller always read, so a pattern that says something else
    // would be accepted here and silently never match there.
    if listing_dir(&pattern).is_none() {
        return Err(format!(
            "read.key_pattern {pattern:?} must have the shape [<dir>/]{{source}}/*.csv"
        ));
    }
    let _ = source;
    Ok(json!({ "key_pattern": pattern }))
}

/// The directory a `[<dir>/]{source}/*.csv` key pattern lists under, before
/// the source's own directory: `""` for the default pattern, `"<dir>"`
/// otherwise. `None` for any other shape.
fn listing_dir(pattern: &str) -> Option<&str> {
    let dir = pattern.strip_suffix("{source}/*.csv")?;
    if dir.is_empty() {
        return Some("");
    }
    let dir = dir.strip_suffix('/')?;
    (!dir.contains('{') && !dir.contains('*')).then_some(dir)
}

/// The prefix the S3 poller lists for a source binding: the connection's
/// prefix joined with the key pattern's directory. The poller appends the
/// source's own directory itself.
#[must_use]
pub fn s3_listing_prefix(connection_prefix: &str, read_spec: Option<&Value>) -> String {
    let pattern = read_spec
        .and_then(|r| r.get("key_pattern"))
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_KEY_PATTERN);
    let dir = listing_dir(pattern).unwrap_or("");
    let base = connection_prefix.trim_end_matches('/');
    match (base.is_empty(), dir.is_empty()) {
        (true, _) => dir.to_string(),
        (false, true) => base.to_string(),
        (false, false) => format!("{base}/{dir}"),
    }
}

/// Whether a source binding is due a poll at `now`: always for `continuous`;
/// for a cron, when a minute the cron matches has passed since the last poll
/// (bounded to the last day). Asking "did a matching minute pass" rather than
/// "does this minute match" is what survives a 60-second tick drifting across
/// a minute boundary and stepping over the one minute a daily cron names.
#[must_use]
pub fn due(
    cadence: &str,
    last_polled_at: Option<chrono::DateTime<chrono::Utc>>,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    if cadence == CONTINUOUS {
        return true;
    }
    let Ok(cron) = crate::cron::Cron::parse(cadence) else {
        return false;
    };
    let now_minute = now.timestamp().div_euclid(60);
    let from = last_polled_at
        .map_or(now_minute, |t| t.timestamp().div_euclid(60) + 1)
        .max(now_minute - 24 * 60);
    (from..=now_minute).any(|minute| {
        chrono::DateTime::from_timestamp(minute * 60, 0).is_some_and(|at| cron.matches_at(at))
    })
}

/// What a Salesforce source reads, validated by the extract job's own
/// parser over exactly the params its schedule will carry — so a saved
/// binding cannot schedule jobs that fail at planning. Returns the read spec
/// to store and the schedule params.
///
/// # Errors
/// The extract parser's own message, or unknown keys.
pub fn salesforce_read_spec(
    raw: Option<&Value>,
    connection_id: &str,
    source: &str,
    binding_id: &str,
) -> Result<(Value, Value), String> {
    const KEYS: [&str; 4] = ["object", "where", "mode", "exclude_converted_leads"];
    let Some(Value::Object(obj)) = raw else {
        return Err("read is required for a salesforce source: {\"object\": \"Contact\"}".into());
    };
    if let Some(unknown) = obj.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!(
            "unknown salesforce read setting {unknown:?}; a salesforce source takes {}",
            KEYS.join(", ")
        ));
    }
    let mut params = serde_json::Map::new();
    for (k, v) in obj {
        params.insert(k.clone(), v.clone());
    }
    params.insert("connection_id".into(), json!(connection_id));
    params.insert("source".into(), json!(source));
    params.insert("binding_id".into(), json!(binding_id));
    let params = Value::Object(params);
    crate::extract_params::ExtractRequest::from_params(&params)
        .map_err(|e| e.trim_start_matches("param: ").to_string())?;
    Ok((Value::Object(obj.clone()), params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadence_is_continuous_for_object_storage_or_a_runnable_cron() {
        assert_eq!(cadence(Provider::S3, "continuous").unwrap(), "continuous");
        assert_eq!(
            cadence(Provider::Salesforce, "0 * * * *").unwrap(),
            "0 * * * *"
        );
        assert!(
            cadence(Provider::Salesforce, "continuous")
                .unwrap_err()
                .contains("cron")
        );
        assert!(
            cadence(Provider::S3, "60 * * * *").is_err(),
            "a cron that never fires"
        );
        assert!(trigger("after_run").is_ok() && trigger("*/15 * * * *").is_ok());
        assert!(trigger("after-run").is_err());
    }

    #[test]
    fn result_kinds_and_formats_are_closed_sets() {
        assert_eq!(
            result_kinds(&["lineage".into(), "golden".into()]).unwrap(),
            vec!["golden", "lineage"]
        );
        assert!(result_kinds(&[]).is_err());
        assert!(result_kinds(&["golden".into(), "golden".into()]).is_err());
        assert!(result_kinds(&["everything".into()]).is_err());
        assert!(format("parquet").is_ok() && format("xlsx").is_err());
        assert!(kinds_in_format(&["duplicates".into()], "csv").is_err());
        assert!(kinds_in_format(&["golden".into(), "lineage".into()], "csv").is_ok());
        assert!(kinds_in_format(&["duplicates".into()], "parquet").is_ok());
    }

    #[test]
    fn a_path_template_cannot_escape_its_prefix_or_collide() {
        let two = vec!["golden".to_string(), "duplicates".to_string()];
        assert!(path_template(DEFAULT_PATH_TEMPLATE, &two).is_ok());
        for (bad, why) in [
            ("/abs/{run_id}", "relative"),
            ("a/../{run_id}/{kind}", "'..'"),
            ("a//{run_id}/{kind}", "empty"),
            ("{dataset}/{kind}.csv", "{run_id}"),
            ("{run_id}.csv", "{kind}"),
            ("{run_id}/{kind}/{secret}", "placeholder"),
            ("{run_id/{kind}", "unclosed"),
        ] {
            let err = path_template(bad, &two).unwrap_err();
            assert!(err.contains(why), "{bad}: {err}");
        }
        assert!(
            path_template("{run_id}.csv", &["golden".to_string()]).is_ok(),
            "one kind needs no {{kind}}"
        );
    }

    #[test]
    fn the_poller_lists_where_the_key_pattern_points() {
        let spec = |p: &str| json!({ "key_pattern": p });
        assert_eq!(s3_listing_prefix("crm/", None), "crm");
        assert_eq!(
            s3_listing_prefix("", Some(&spec("inbound/{source}/*.csv"))),
            "inbound"
        );
        assert_eq!(
            s3_listing_prefix("crm", Some(&spec("in/bound/{source}/*.csv"))),
            "crm/in/bound"
        );
        for bad in [
            "{source}/*.json",
            "*.csv",
            "x/{source}/y/*.csv",
            "{source}*/*.csv",
        ] {
            assert!(s3_read_spec(Some(&spec(bad)), "crm").is_err(), "{bad}");
        }
    }

    #[test]
    fn a_cron_cadence_polls_once_per_matching_minute() {
        let at = |s: &str| {
            chrono::DateTime::parse_from_rfc3339(s)
                .unwrap()
                .with_timezone(&chrono::Utc)
        };
        let now = at("2026-12-05T10:15:20Z");
        assert!(due("continuous", Some(now), now));
        assert!(due("15 10 * * *", None, now));
        assert!(due("15 10 * * *", Some(at("2026-12-05T10:14:59Z")), now));
        assert!(
            !due("15 10 * * *", Some(at("2026-12-05T10:15:01Z")), now),
            "already polled this minute"
        );
        assert!(!due("16 10 * * *", None, now), "not this minute");
        assert!(
            due(
                "15 10 * * *",
                Some(at("2026-12-05T10:14:00Z")),
                at("2026-12-05T10:16:05Z")
            ),
            "a tick that stepped over the matching minute still fires it"
        );
        assert!(
            !due(
                "15 10 * * *",
                Some(at("2026-12-05T10:15:30Z")),
                at("2026-12-05T10:16:05Z")
            ),
            "and only once"
        );
        assert!(!due("not a cron", None, now));
    }

    #[test]
    fn read_specs_validate_through_the_parsers_that_will_run_them() {
        assert_eq!(
            s3_read_spec(None, "crm").unwrap(),
            json!({ "key_pattern": DEFAULT_KEY_PATTERN })
        );
        assert!(s3_read_spec(Some(&json!({ "key_pattern": "../x" })), "crm").is_err());
        assert!(s3_read_spec(Some(&json!({ "bucket": "x" })), "crm").is_err());
        let (spec, params) =
            salesforce_read_spec(Some(&json!({ "object": "Lead" })), "c1", "crm", "b1").unwrap();
        assert_eq!(spec, json!({ "object": "Lead" }));
        assert_eq!(params["binding_id"], "b1");
        assert_eq!(params["connection_id"], "c1");
        assert!(salesforce_read_spec(None, "c1", "crm", "b1").is_err());
        assert!(
            salesforce_read_spec(
                Some(&json!({ "object": "Lead", "mode": "delta" })),
                "c1",
                "crm",
                "b1"
            )
            .unwrap_err()
            .contains("mode")
        );
        assert!(
            salesforce_read_spec(
                Some(&json!({ "object": "Lead", "connection_id": "x" })),
                "c1",
                "crm",
                "b1"
            )
            .is_err(),
            "the binding, not the read spec, names the connection"
        );
    }
}
