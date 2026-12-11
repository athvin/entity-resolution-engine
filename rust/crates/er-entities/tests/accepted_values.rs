use er_entities::{dataset::Dataset, org::Org};
use serde_json::{Value, json};

fn dataset_json(entity_type: Value) -> Value {
    json!({
        "id": "dataset-1",
        "org_id": "org-1",
        "name": "default",
        "display_name": null,
        "entity_type": entity_type,
        "config_path": "config.yaml",
        "env": {},
        "drop_root": null,
        "s3_ingest_bucket": null,
        "s3_ingest_prefix": null,
        "active_config_version": null,
        "state": "active",
        "sample": null,
        "created_at": "2024-01-01T00:00:00Z",
        "updated_at": "2024-01-01T00:00:00Z"
    })
}

fn org_json(plan: Value) -> Value {
    json!({
        "id": "org-1",
        "name": "acme",
        "config_path": "config.yaml",
        "env": {},
        "drop_root": null,
        "s3_ingest_bucket": null,
        "s3_ingest_prefix": null,
        "active_config_version": null,
        "state": "active",
        "max_concurrent_jobs": null,
        "record_allowance": null,
        "plan": plan,
        "created_at": "2024-01-01T00:00:00Z",
        "updated_at": "2024-01-01T00:00:00Z"
    })
}

#[test]
fn accepted_values_are_enforced_when_deserializing() {
    let dataset: Dataset = serde_json::from_value(dataset_json(json!("person"))).unwrap();
    assert_eq!(dataset.entity_type, "person");
    let error = serde_json::from_value::<Dataset>(dataset_json(json!("company")))
        .unwrap_err()
        .to_string();
    assert!(error.contains("person, account"), "{error}");
    assert!(serde_json::from_value::<Dataset>(dataset_json(Value::Null)).is_err());

    let org: Org = serde_json::from_value(org_json(json!("free"))).unwrap();
    assert_eq!(org.plan.as_deref(), Some("free"));
    let org: Org = serde_json::from_value(org_json(Value::Null)).unwrap();
    assert_eq!(org.plan, None);
    assert!(serde_json::from_value::<Org>(org_json(json!("paid"))).is_err());
}
