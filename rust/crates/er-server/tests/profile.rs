//! Profiling through the request interface used by the DAG task, over a real
//! DuckLake (gated on `DEDUPE_E2E_DUCKLAKE=1`).
//!
//! Run with e.g.
//!   DEDUPE_E2E_DUCKLAKE=1 cargo test -p er-server --test main profile

use std::path::PathBuf;

use er_server::profile_params::ProfileRequest;

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const NICKNAMES: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");

fn repo_fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

fn lake_count(session: &dedupe_core::Session, relation: &str) -> i64 {
    session
        .query_strings(&format!("select count(*) from lake.main.{relation}"))
        .unwrap()[0][0]
        .parse()
        .unwrap()
}

#[test]
fn a_profile_request_runs_and_does_not_duplicate_an_unchanged_corpus() {
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping profile e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    // A corpus to profile: ingest + standardize base_10 into a per-org lake.
    let tmp = std::env::temp_dir().join(format!("er_profile_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let session = er_cli::open_lake(&catalog, &data_path).unwrap();
    let config = er_config::load_config_str(TEST_YAML).unwrap();

    let lexicon: Vec<(String, String)> = NICKNAMES
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    er_cli::seed_lexicon(&session, &lexicon).unwrap();
    for source in ["crm", "billing", "webforms"] {
        let csv =
            std::fs::read_to_string(repo_fixture(&format!("base_10/base/{source}.csv"))).unwrap();
        er_cli::run_ingest(
            &session,
            &config,
            source,
            &csv,
            "01BATCH0000000000000000BASE",
            "2026-01-01 00:00:00",
            false,
        )
        .unwrap();
    }
    er_cli::run_standardize(&session, &config, "2026-01-01 00:00:00").unwrap();

    let params = serde_json::json!({"subject": "standardized", "tier": 1});
    ProfileRequest::from_params(&params)
        .unwrap()
        .run(&session, false, "2026-01-02 00:00:00")
        .unwrap();

    assert_eq!(
        lake_count(&session, "profile_runs"),
        1,
        "the profile run was recorded"
    );
    let columns = lake_count(&session, "column_profiles");
    assert!(columns > 0, "every profiled column has a row");

    // The content digest is the cache key, so an unchanged corpus does not
    // accumulate rows when the schedule fires again.
    ProfileRequest::from_params(&params)
        .unwrap()
        .run(&session, false, "2026-01-03 00:00:00")
        .unwrap();
    assert_eq!(
        lake_count(&session, "profile_runs"),
        1,
        "re-profiling an unchanged corpus rewrites its row rather than appending"
    );
    assert_eq!(
        lake_count(&session, "column_profiles"),
        columns,
        "nor does it duplicate the per-column rows"
    );

    // A raw profile needs a source, and a refused request writes nothing.
    let err = ProfileRequest::from_params(&serde_json::json!({"subject": "raw"})).unwrap_err();
    assert!(
        err.contains("source"),
        "the refusal should name the missing param, got {err:?}"
    );
    assert_eq!(
        lake_count(&session, "profile_runs"),
        1,
        "a refused profile writes nothing"
    );

    // `profile` is schedulable, and the scheduler's bare `{}` is a valid
    // request — the pairing `dispatch_coverage.rs` checks structurally.
    assert!(
        er_server::SCHEDULABLE_KINDS.contains(&"profile"),
        "profile must be schedulable for a drift series to exist"
    );
    let defaulted = ProfileRequest::from_params(&serde_json::json!({})).unwrap();
    assert_eq!(defaulted.tier, 1);
    assert!(defaulted.options.exact_distinct);

    let _ = std::fs::remove_dir_all(&tmp);
}
