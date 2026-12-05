//! The source-grain rules (P013–P017), each with a case it fires on and one it
//! stays quiet on, built from literals like the rest of the registry's
//! fixtures.

use er_profile::{DeliveryMeasure, Grain, GrainColumnMeasure, GrainContext, grain_findings};

fn mapping(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(a, c)| ((*a).to_string(), (*c).to_string()))
        .collect()
}

fn columns(names: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
    out.sort();
    out
}

/// A clean accounts export: one row per account, unique keys.
fn accounts_delivery() -> DeliveryMeasure {
    DeliveryMeasure {
        batch: "run-1".into(),
        rows: 1000,
        columns: columns(&["AccountId", "Name", "Website", "Phone", "Updated"]),
        key_blank_rows: 0,
        duplicated_keys: 0,
        rows_in_duplicated_keys: 0,
        grain_columns: vec![
            GrainColumnMeasure {
                attribute: "domain".into(),
                column: "Website".into(),
                populated_rows: 1000,
                distinct_values: 980,
            },
            GrainColumnMeasure {
                attribute: "company_name".into(),
                column: "Name".into(),
                populated_rows: 1000,
                distinct_values: 960,
            },
        ],
    }
}

/// A contacts export: many rows per company, person-shaped columns.
fn contacts_delivery() -> DeliveryMeasure {
    DeliveryMeasure {
        batch: "run-2".into(),
        rows: 1000,
        columns: columns(&[
            "ContactId",
            "FirstName",
            "LastName",
            "Title",
            "Email",
            "Company",
        ]),
        key_blank_rows: 0,
        duplicated_keys: 0,
        rows_in_duplicated_keys: 0,
        grain_columns: vec![GrainColumnMeasure {
            attribute: "company_name".into(),
            column: "Company".into(),
            populated_rows: 1000,
            distinct_values: 120,
        }],
    }
}

fn ctx<'a>(
    grain: Grain,
    key: &'a str,
    map: &'a [(String, String)],
    repeated: &'a [(String, Vec<String>)],
    delivery: Option<&'a DeliveryMeasure>,
) -> GrainContext<'a> {
    GrainContext {
        grain,
        source: "crm",
        record_id_column: key,
        mapping: map,
        repeated_attributes: repeated,
        delivery,
    }
}

fn codes(found: &[er_profile::Finding]) -> Vec<&'static str> {
    found.iter().map(|f| f.code.0).collect()
}

#[test]
fn a_clean_accounts_export_is_silent() {
    let map = mapping(&[("company_name", "Name"), ("domain", "Website")]);
    let d = accounts_delivery();
    let found = grain_findings(&ctx(Grain::Account, "AccountId", &map, &[], Some(&d)));
    assert_eq!(codes(&found), Vec::<&str>::new(), "{found:?}");
}

#[test]
fn nothing_delivered_means_only_the_mapping_rules_speak() {
    let map = mapping(&[("company_name", "Name")]);
    let found = grain_findings(&ctx(Grain::Account, "AccountId", &map, &[], None));
    assert!(found.is_empty(), "{found:?}");
}

/// Acceptance (#1612): a contacts file mapped into an account dataset warns,
/// and the warning names the column evidence.
#[test]
fn a_contacts_file_in_an_account_dataset_warns_naming_its_evidence() {
    let map = mapping(&[("company_name", "Company")]);
    let d = contacts_delivery();
    let found = grain_findings(&ctx(Grain::Account, "ContactId", &map, &[], Some(&d)));
    assert_eq!(codes(&found), vec!["P015"], "{found:?}");
    let f = &found[0];
    assert_eq!(f.severity, er_profile::Severity::Warning);
    assert!(!f.blocks, "a grain mismatch advises; it does not refuse");
    assert_eq!(f.column_name, "Company");
    for needle in [
        "`Company`",
        "company_name",
        "8.3 rows per value",
        "`FirstName`",
        "`LastName`",
        "`Title`",
        "one golden record per account",
    ] {
        assert!(
            f.message.contains(needle),
            "{needle} missing: {}",
            f.message
        );
    }
    assert_eq!(
        f.detail["finer_grain_columns"].as_array().map(Vec::len),
        Some(3)
    );
}

#[test]
fn heavy_duplication_without_evidence_needs_the_higher_ratio() {
    let map = mapping(&[("company_name", "Name")]);
    let mut d = accounts_delivery();
    d.grain_columns = vec![GrainColumnMeasure {
        attribute: "company_name".into(),
        column: "Name".into(),
        populated_rows: 1000,
        // Two copies of everything: a messy accounts file, not a contacts one.
        distinct_values: 500,
    }];
    let found = grain_findings(&ctx(Grain::Account, "AccountId", &map, &[], Some(&d)));
    assert!(
        found.is_empty(),
        "2 rows per account is duplication: {found:?}"
    );

    d.grain_columns[0].distinct_values = 250;
    let found = grain_findings(&ctx(Grain::Account, "AccountId", &map, &[], Some(&d)));
    assert_eq!(
        codes(&found),
        vec!["P015"],
        "4 rows per account is not: {found:?}"
    );
    assert!(found[0].message.contains("may not be one row per account"));
}

#[test]
fn a_tiny_file_says_nothing_about_grain() {
    let map = mapping(&[("company_name", "Company")]);
    let mut d = contacts_delivery();
    d.rows = 10;
    d.grain_columns[0].populated_rows = 10;
    d.grain_columns[0].distinct_values = 1;
    let found = grain_findings(&ctx(Grain::Account, "ContactId", &map, &[], Some(&d)));
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_person_dataset_reads_the_email_ratio_alone() {
    let map = mapping(&[("email", "Email")]);
    let mut d = contacts_delivery();
    d.grain_columns = vec![GrainColumnMeasure {
        attribute: "email".into(),
        column: "Email".into(),
        populated_rows: 900,
        distinct_values: 200,
    }];
    let found = grain_findings(&ctx(Grain::Person, "ContactId", &map, &[], Some(&d)));
    assert_eq!(codes(&found), vec!["P015"], "{found:?}");
    assert!(
        found[0].message.contains("one row per person"),
        "{}",
        found[0].message
    );
}

/// Acceptance (#1612): a duplicated record key blocks, with the offending keys
/// COUNTED and never listed.
#[test]
fn a_repeated_record_key_blocks_and_is_counted_not_listed() {
    let map = mapping(&[("company_name", "Name"), ("domain", "Website")]);
    let mut d = accounts_delivery();
    d.duplicated_keys = 37;
    d.rows_in_duplicated_keys = 84;
    let found = grain_findings(&ctx(Grain::Account, "AccountId", &map, &[], Some(&d)));
    assert_eq!(codes(&found), vec!["P013"], "{found:?}");
    let f = &found[0];
    assert!(f.blocks);
    assert_eq!(f.severity, er_profile::Severity::Error);
    assert!(f.message.contains("37 key values"), "{}", f.message);
    assert!(f.message.contains("84 of 1000 rows"), "{}", f.message);
    // The detail carries counts and names only.
    let keys: Vec<&String> = f.detail.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "batch",
            "duplicated_keys",
            "record_id_column",
            "rows",
            "rows_in_duplicated_keys",
            "source"
        ]
    );
}

#[test]
fn a_missing_or_blank_record_key_blocks() {
    let map = mapping(&[("company_name", "Name")]);
    let d = accounts_delivery();
    let found = grain_findings(&ctx(Grain::Account, "AcctID", &map, &[], Some(&d)));
    assert_eq!(codes(&found), vec!["P014"], "{found:?}");
    assert!(found[0].blocks);
    assert!(
        found[0].message.contains("no such column"),
        "{}",
        found[0].message
    );
    assert!(
        found[0].message.contains("`AccountId`"),
        "names what IS delivered"
    );

    let mut blank = accounts_delivery();
    blank.key_blank_rows = 12;
    let found = grain_findings(&ctx(Grain::Account, "AccountId", &map, &[], Some(&blank)));
    assert_eq!(codes(&found), vec!["P014"], "{found:?}");
    assert!(
        found[0].message.contains("blank on 12 of 1000 rows"),
        "{}",
        found[0].message
    );
}

#[test]
fn an_attribute_mapped_twice_blocks_naming_the_dropped_column() {
    let map = mapping(&[("email", "WorkEmail")]);
    let repeated = vec![(
        "email".to_string(),
        vec!["Email".to_string(), "WorkEmail".to_string()],
    )];
    let found = grain_findings(&ctx(Grain::Person, "Id", &map, &repeated, None));
    assert_eq!(codes(&found), vec!["P016"], "{found:?}");
    assert!(found[0].blocks);
    assert!(
        found[0].message.contains("so `Email` is silently ignored"),
        "{}",
        found[0].message
    );
    assert_eq!(found[0].detail["kept"], "WorkEmail");
}

#[test]
fn a_mapped_column_the_delivery_lacks_warns_per_column() {
    let map = mapping(&[
        ("company_name", "Name"),
        ("phone", "Phone_Nbr"),
        ("domain", "Website"),
    ]);
    let d = accounts_delivery();
    let found = grain_findings(&ctx(Grain::Account, "AccountId", &map, &[], Some(&d)));
    assert_eq!(codes(&found), vec!["P017"], "{found:?}");
    assert!(!found[0].blocks);
    assert_eq!(found[0].column_name, "Phone_Nbr");
    assert!(found[0].message.contains("maps `phone` to `Phone_Nbr`"));
}

#[test]
fn only_the_lost_input_rules_block() {
    let blocking: Vec<&str> = er_profile::rule_infos()
        .iter()
        .filter(|i| i.blocks)
        .map(|i| i.code.0)
        .collect();
    assert_eq!(blocking, ["P013", "P014", "P016"]);
}

#[test]
fn the_grain_reads_from_the_entity_type() {
    assert_eq!(Grain::parse("account"), Some(Grain::Account));
    assert_eq!(Grain::parse("person"), Some(Grain::Person));
    assert_eq!(Grain::parse("household"), None);
    assert_eq!(
        Grain::Account.golden_record(),
        "one golden record per account"
    );
    assert_eq!(Grain::Account.key_attributes(), ["domain", "company_name"]);
}
