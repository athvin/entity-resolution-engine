//! The browser's bounded projection of the task ledger.

use std::sync::LazyLock;

use er_entities::task_instance::TaskInstance;
use serde_json::{Map, Value, json};

const MAX_TEXT: usize = 160;
const MAX_LIST: usize = 24;
const MAX_POINTS: usize = 200;

pub(super) fn browser_task(row: &TaskInstance) -> Option<Value> {
    let id = text(Some(&row.id))?;
    let task_id = text(Some(&row.task_id))?;
    let state = text(Some(&row.state))?;
    Some(json!({
        "id": id,
        "task_id": task_id,
        "kind": text(Some(&row.kind)).unwrap_or_else(|| "pod".into()),
        "state": state,
        "try_number": row.try_number,
        "live": row.live,
        "archived_reason": text(row.archived_reason.as_deref()),
        "error_class": text(row.error_class.as_deref()),
        "error_detail": row.error_detail.as_ref().map(|value| bound_text(value, 2_000)),
        "resource_class": text(row.resource_class.as_deref()),
        "escalated_from": text(row.escalated_from.as_deref()),
        "launches": row.launches,
        "max_tries": row.max_tries,
        "outcome": text(row.outcome.as_deref()),
        "termination_reason": text(row.termination_reason.as_deref()),
        "scheduled_at": row.scheduled_at,
        "queued_at": row.queued_at,
        "started_at": row.started_at,
        "finished_at": row.finished_at,
        "facts": facts(&task_id, row.counters.as_ref(), row.output.as_ref()),
    }))
}

fn bound_text(value: &str, max_units: usize) -> String {
    String::from_utf16_lossy(&value.encode_utf16().take(max_units).collect::<Vec<_>>())
}

fn text(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| !value.is_empty())
        .map(|value| bound_text(value, MAX_TEXT))
}

fn count(value: &Value) -> Option<Value> {
    value
        .as_f64()
        .filter(|number| *number >= 0.0)
        .map(|_| value.clone())
}

fn names(value: &Value) -> impl Iterator<Item = String> + '_ {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|value| text(value.as_str()))
        .take(MAX_LIST)
}

fn plan_doc<'a>(output: &'a Value, name: &str) -> Option<&'a Map<String, Value>> {
    if output["plan"].as_str()? != name {
        return None;
    }
    output["doc"].as_object()
}

fn entity_changes(output: &Value) -> Option<Value> {
    let values = plan_doc(output, "finish_report")?
        .get("entity_counts")?
        .as_array()?;
    Some(Value::Array(values.iter().filter_map(|row| {
        let kind = text(row["event_type"].as_str())?;
        Some(json!({"kind": kind.strip_prefix("entity.").unwrap_or(&kind), "n": count(&row["n"])?}))
    }).take(MAX_LIST).collect()))
}

fn field_bits(line: &str) -> Option<Value> {
    static PATTERN: LazyLock<regex_lite::Regex> = LazyLock::new(|| {
        regex_lite::Regex::new(r"^(.+?)\s+(-?[0-9]+(?:\.[0-9]+)?)\s+bits$")
            .expect("field bits regex")
    });
    let captures = PATTERN.captures(line.trim())?;
    let bits = captures[2]
        .parse::<f64>()
        .ok()
        .filter(|bits| bits.is_finite())?;
    Some(json!({"field": &captures[1], "bits": bits}))
}

fn convergence(value: &Value) -> Vec<Value> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let rule = text(row["rule"].as_str())?;
            let changes: Vec<_> = row["changes"]
                .as_array()?
                .iter()
                .filter_map(count)
                .take(MAX_POINTS)
                .collect();
            Some(json!({"rule": rule, "changes": changes}))
        })
        .take(MAX_LIST)
        .collect()
}

fn clustering(counters: &Value) -> Option<Value> {
    Some(json!({
        "records": count(&counters["records"])?,
        "entities": count(&counters["entities"])?,
        "multiRecordEntities": count(&counters["multi_record_entities"]),
        "links": count(&counters["links"]),
        "linksCut": count(&counters["links_cut"]),
        "neverUnsatisfiable": count(&counters["never_unsatisfiable"]),
    }))
}

fn training(counters: &Value) -> Option<Value> {
    let sessions = count(&counters["em_sessions"])?;
    Some(json!({
        "labelsUsed": count(&counters["labels_used"]),
        "sessions": sessions,
        "converged": counters["em_converged"].as_bool(),
        "maxIterations": count(&counters["em_max_iterations"]),
        "notConverged": names(&counters["em_not_converged"]).collect::<Vec<_>>(),
        "levelsDefaulted": names(&counters["levels_defaulted"]).collect::<Vec<_>>(),
        "fullAgreementBits": count(&counters["full_agreement_bits"]),
        "bitsPerField": names(&counters["bits_per_field"]).filter_map(|line| field_bits(&line)).collect::<Vec<_>>(),
        "scaleDiverges": counters["assumed_scale_diverges"].as_bool(),
        "convergence": convergence(&counters["em_convergence"]),
    }))
}

fn facts(task: &str, counters: Option<&Value>, output: Option<&Value>) -> Value {
    let counters = counters.unwrap_or(&Value::Null);
    let output = output.unwrap_or(&Value::Null);
    let count_fields: &[(&str, &str)] = match task {
        "init" => &[("deliveries", "deliveries"), ("members", "members")],
        "ingest" => &[("deliveries", "deliveries")],
        "standardize" => &[("rows", "cleanedRecords")],
        "match" => &[
            ("members", "members"),
            ("pairs_stored", "pairsStored"),
            ("pairs_auto_merge", "pairsAutoMerge"),
        ],
        "golden" => &[("golden_records", "goldenRecords")],
        "assemble" => &[("open_reviews", "openReviews")],
        "drain_actions" => &[("drained", "drained")],
        "apply_staged" => &[("applied", "applied")],
        "write_back_scan" => &[("write_back", "writeBack")],
        "profile" => &[
            ("columns_profiled", "columnsProfiled"),
            ("rows_read", "rowsRead"),
            ("findings", "findings"),
        ],
        "export" => &[("rows", "rows"), ("bytes", "bytes")],
        "materialize_previews" => &[
            ("previews", "previews"),
            ("affected", "affected"),
            ("excluded", "excluded"),
        ],
        _ => &[],
    };
    let mut facts: Map<_, _> = count_fields
        .iter()
        .filter_map(|(input, output)| {
            count(&counters[input]).map(|value| ((*output).into(), value))
        })
        .collect();
    let mut put = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            facts.insert(name.into(), value);
        }
    };
    match task {
        "init" => {
            if let Some(plan) = plan_doc(output, "run_plan") {
                put(
                    "mode",
                    text(plan.get("mode").and_then(Value::as_str)).map(Value::String),
                );
                put(
                    "rebuildReason",
                    text(plan.get("rebuild_reason").and_then(Value::as_str)).map(Value::String),
                );
            }
            put("promoted", counters["promoted"].as_bool().map(Value::Bool));
        }
        "reconcile" => put("clustering", clustering(counters)),
        "finish" => put("entityChanges", entity_changes(output)),
        "train" => put("training", training(counters)),
        _ => {}
    }
    Value::Object(facts)
}

#[cfg(test)]
mod tests {
    use super::facts;
    use serde_json::json;

    #[test]
    fn only_task_specific_facts_leave_the_ledger() {
        let counters = json!({"applied": 6, "drained": 1, "write_back": 10, "rows": "6"});
        let raw = json!({"plan":"actions","doc":{"action":{"example_field":"private value"}}});
        assert_eq!(
            facts("apply_staged", Some(&counters), Some(&raw)),
            json!({"applied":6})
        );
        assert_eq!(facts("standardize", Some(&counters), None), json!({}));
        assert_eq!(facts("future_task", Some(&counters), Some(&raw)), json!({}));

        let training = json!({"em_sessions": 1, "bits_per_field": ["email 12.7 bits", "private value"], "em_convergence": [{"rule":"same email", "changes":[0.2,"invalid",0.01]}]});
        let training = facts("train", Some(&training), None);
        assert_eq!(
            training["training"]["bitsPerField"],
            json!([{"field":"email","bits":12.7}])
        );
        assert_eq!(
            training["training"]["convergence"],
            json!([{"rule":"same email","changes":[0.2,0.01]}])
        );
    }
}
