//! P2 end-to-end gates (behind `DEDUPE_E2E_DUCKLAKE=1`, like dedupe-cli's
//! cli_e2e, since they install the `ducklake` extension): run the pipeline
//! stages over a REAL DuckLake catalog and assert the lake relations match
//! base_10's committed goldens — the same oracles the in-memory stage gates use,
//! now proving the lake orchestration end to end.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use dedupe_core::Session;
use er_config::{Config, load_config_str};
use er_hash::std_hash::{STD_HASH_COLUMNS, StdValue, table_content_hash};

/// base_10's committed match model (frozen settings + TF snapshot).
fn match_model(session: &Session) {
    let config = load_config_str(include_str!("fixtures/test.yaml")).unwrap();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    er_cli::run_match(
        session,
        &config,
        &er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "v0001",
            tf_snapshot_id: "01JWMDTFSNAP00000000000001",
        },
        0.60,
        "01RUNMATCH0000000000000000",
        "2026-01-02 00:00:00",
    )
    .unwrap();
}

/// Partition from `entity_id -> members` rows: set of clusters (id-insensitive).
fn partition(pairs: &[(String, String)]) -> BTreeSet<BTreeSet<String>> {
    let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (entity, member) in pairs {
        by.entry(entity.clone()).or_default().insert(member.clone());
    }
    by.into_values().collect()
}

fn enabled() -> bool {
    std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() == Ok("1")
}

fn repo_fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

/// Open a fresh lake under a per-test temp dir (tests run in parallel) and seed
/// the nickname lexicon. Returns the session, config, and temp dir.
fn open_seeded_lake(tag: &str) -> (Session, Config, PathBuf) {
    let tmp = std::env::temp_dir().join(format!("er_cli_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();

    let session = er_cli::open_lake(&catalog, &data_path).unwrap();
    let config = load_config_str(include_str!("fixtures/test.yaml")).unwrap();

    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    er_cli::seed_lexicon(&session, &lexicon).unwrap();
    (session, config, tmp)
}

/// Open a seeded lake and run ingest + standardize over base_10's base delivery.
fn standardized_lake(tag: &str) -> (Session, Config, PathBuf) {
    let (session, config, tmp) = open_seeded_lake(tag);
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
    (session, config, tmp)
}

/// Resolve one phase of a scenario through the lake: ingest every delivered
/// source, standardize, match, reconcile. Returns the membership partition.
fn resolve_phase_through_lake(
    session: &Session,
    config: &Config,
    scenario: &str,
    phase: &str,
    batch_id: &str,
    ts: &str,
) -> BTreeSet<BTreeSet<String>> {
    for source in ["crm", "billing", "webforms"] {
        let path = repo_fixture(&format!("{scenario}/{phase}/{source}.csv"));
        if let Ok(csv) = std::fs::read_to_string(&path) {
            er_cli::run_ingest(session, config, source, &csv, batch_id, ts, false).unwrap();
        }
    }
    er_cli::run_standardize(session, config, ts).unwrap();
    match_model(session);
    er_cli::run_reconcile(session, config, batch_id, ts).unwrap();
    let rows: Vec<(String, String)> = session
        .query_strings(&format!(
            "select entity_id, record_key from {}",
            er_cli::ENTITY_MEMBERSHIP
        ))
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    partition(&rows)
}

/// A fresh lake with one scenario phase delivered and standardized, matched
/// through `run_all` in `mode` — the whole chain, so the mode dispatch in
/// `run_all` is what is under test rather than a stage called directly.
fn run_all_phase(
    session: &Session,
    config: &Config,
    scenario: &str,
    phase: &str,
    run_id: &str,
    ts: &str,
    mode: &str,
) {
    let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
        .iter()
        .filter_map(|s| {
            std::fs::read_to_string(repo_fixture(&format!("{scenario}/{phase}/{s}.csv")))
                .ok()
                .map(|csv| ((*s).to_string(), csv))
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    er_cli::run_all(
        session,
        config,
        &er_cli::PipelineInputs {
            mode,
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon_pairs(),
            ignore_words: &[],
            deliveries: &deliveries,
            model: &er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            run_id,
            ingested_at: ts,
            scored_at: ts,
            run_at: ts,
        },
    )
    .unwrap();
}

fn lexicon_pairs() -> Vec<(String, String)> {
    include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect()
}

/// Every ACTIVE score as `(rec_a_key, rec_b_key) -> probability`, rendered as a
/// string so the comparison is bit-exact rather than within a tolerance.
fn active_scores(session: &Session) -> BTreeMap<(String, String), String> {
    session
        .query_strings(&format!(
            "select rec_a_key, rec_b_key, cast(match_probability as varchar)
             from {} where is_active order by rec_a_key, rec_b_key",
            er_cli::MATCH_SCORES
        ))
        .unwrap()
        .into_iter()
        .map(|r| ((r[0].clone(), r[1].clone()), r[2].clone()))
        .collect()
}

fn membership_golden(scenario: &str, phase: &str) -> BTreeSet<BTreeSet<String>> {
    let csv = std::fs::read_to_string(repo_fixture(&format!(
        "{scenario}/expected/{phase}/membership.csv"
    )))
    .unwrap();
    let mut rows: Vec<(String, String)> = Vec::new();
    for line in csv.lines().skip(1).filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.split(',').collect();
        rows.push((f[3].to_string(), format!("{}:{}", f[1], f[2])));
    }
    partition(&rows)
}

/// Mirror of er-standardize's std_hashes gate column render.
fn render_col(column: &str) -> String {
    match column {
        "name_variants" => "array_to_string(name_variants, chr(31))".to_string(),
        "email_valid" | "phone_valid" | "birth_date" | "updated_at_source" => {
            format!("coalesce(cast({column} as varchar), '')")
        }
        _ => format!("coalesce({column}, '')"),
    }
}

#[test]
fn ingest_and_standardize_through_ducklake_match_golden() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, _config, tmp) = standardized_lake("std");

    let select_cols: Vec<String> = STD_HASH_COLUMNS.iter().map(|c| render_col(c)).collect();
    let rows = session
        .query_strings(&format!(
            "select source_system, source_record_id, {} from {}",
            select_cols.join(", "),
            er_cli::INT_STD_RECORDS
        ))
        .unwrap();
    let mut computed: BTreeMap<(String, String), String> = BTreeMap::new();
    for row in &rows {
        let mut vals: BTreeMap<String, StdValue> = BTreeMap::new();
        for (i, column) in STD_HASH_COLUMNS.iter().enumerate() {
            vals.insert((*column).to_string(), StdValue::Text(row[2 + i].clone()));
        }
        computed.insert(
            (row[0].clone(), row[1].clone()),
            table_content_hash(&vals).unwrap(),
        );
    }

    let golden =
        std::fs::read_to_string(repo_fixture("base_10/expected/base/std_hashes.csv")).unwrap();
    let mut expected: BTreeMap<(String, String), String> = BTreeMap::new();
    for line in golden.lines().skip(1).filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.split(',').collect();
        expected.insert((f[0].to_string(), f[1].to_string()), f[2].to_string());
    }

    assert_eq!(
        computed.len(),
        23,
        "expected 23 current std rows in the lake"
    );
    assert_eq!(
        computed, expected,
        "lake int_std_records std_hashes differ from the committed golden"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn match_through_ducklake_matches_golden() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("match");

    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    er_cli::run_match(
        &session,
        &config,
        &er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "v0001",
            tf_snapshot_id: "01JWMDTFSNAP00000000000001",
        },
        0.60, // review_low
        "01RUNMATCH0000000000000000",
        "2026-01-02 00:00:00",
    )
    .unwrap();

    // Load the committed golden (rec_a_key, rec_b_key, match_probability) and
    // compare in SQL (DOUBLE vs DOUBLE) at 1e-10.
    let golden_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/match_scores_base_10.csv")
        .to_string_lossy()
        .replace('\'', "''");
    session
        .execute_batch(&format!(
            "create temp table golden as select * from read_csv('{golden_path}', header = true, \
             columns = {{'rec_a_key': 'VARCHAR', 'rec_b_key': 'VARCHAR', 'match_probability': 'DOUBLE'}})"
        ))
        .unwrap();

    let lake_n = session
        .query_strings(&format!("select count(*) from {}", er_cli::MATCH_SCORES))
        .unwrap()[0][0]
        .clone();
    assert_eq!(
        lake_n, "19",
        "expected 19 scored pairs in lake.match_scores"
    );

    let diff = session
        .count(&format!(
            "(
               (select rec_a_key, rec_b_key from {ms} except select rec_a_key, rec_b_key from golden)
               union all
               (select rec_a_key, rec_b_key from golden except select rec_a_key, rec_b_key from {ms})
             )",
            ms = er_cli::MATCH_SCORES,
        ))
        .unwrap();
    assert_eq!(
        diff, 0,
        "{diff} canonical pairs differ from the match golden"
    );

    let max_abs_diff = session
        .query_scalar_f64(&format!(
            "select coalesce(max(abs(m.match_probability - g.match_probability)), 0.0) \
             from {ms} m join golden g using (rec_a_key, rec_b_key)",
            ms = er_cli::MATCH_SCORES,
        ))
        .unwrap();
    assert!(
        max_abs_diff <= 1e-10,
        "max |match_probability - golden| = {max_abs_diff:e} exceeds 1e-10"
    );

    // The evidence waterfall is populated (NOT NULL) for every scored pair.
    let null_evidence = session
        .count(&format!(
            "(select 1 from {ms} where evidence is null)",
            ms = er_cli::MATCH_SCORES
        ))
        .unwrap();
    assert_eq!(null_evidence, 0, "every scored pair must carry evidence");

    // Refusing a different model must leave the prior active scores intact.
    let mut limited = config.clone();
    limited.max_candidate_pairs_per_rule = Some(0);
    let failure = er_cli::run_match(
        &session,
        &limited,
        &er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "oversized",
            tf_snapshot_id: "oversized",
        },
        0.60,
        "rejected",
        "2026-01-03 00:00:00",
    )
    .unwrap_err();
    assert!(
        failure.to_string().contains("candidate pairs"),
        "{failure:#}"
    );
    assert_eq!(
        session
            .count(&format!(
                "(select 1 from {} where is_active and model_version = 'v0001')",
                er_cli::MATCH_SCORES
            ))
            .unwrap(),
        19
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// #798's load-bearing regression: the recorded comparator algorithm version
/// is a RECORD, not a scoring input. A model whose stamp is not the current
/// version — the shape "the implementation changed underneath this model"
/// takes — must re-group to an identical partition, because scoring executes
/// the comparator SQL frozen in the model's own document, never re-derived.
#[test]
fn the_recorded_comparator_version_does_not_change_the_groups() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    let mut stamped: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap())
            .unwrap();
    stamped["comparator_algorithm_version"] = serde_json::Value::from(99u64);
    let stamped = serde_json::to_string_pretty(&stamped).unwrap();
    let committed = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();

    let partition_with = |tag: &str, model_json: &str| {
        let (session, config, tmp) = standardized_lake(tag);
        let tf_csv = repo_fixture("model_test_v1.tf.csv");
        er_cli::run_match(
            &session,
            &config,
            &er_cli::MatchModel {
                settings_json: model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            0.60,
            "01RUNMATCH0000000000000000",
            "2026-01-02 00:00:00",
        )
        .unwrap();
        er_cli::run_reconcile(
            &session,
            &config,
            "01RUNRECON0000000000000000",
            "2026-01-02 00:00:00",
        )
        .unwrap();
        let rows: Vec<(String, String)> = session
            .query_strings(&format!(
                "select entity_id, record_key from {}",
                er_cli::ENTITY_MEMBERSHIP
            ))
            .unwrap()
            .into_iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect();
        let _ = std::fs::remove_dir_all(&tmp);
        partition(&rows)
    };

    let base = partition_with("algo_ver_base", &committed);
    let restamped = partition_with("algo_ver_99", &stamped);
    assert_eq!(
        base, restamped,
        "a model stamped with a comparator version that is not the current one \
         must group identically"
    );
}

#[test]
fn reconcile_through_ducklake_matches_golden() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("recon");
    match_model(&session);
    let report = er_cli::run_reconcile(
        &session,
        &config,
        "01RUNRECON0000000000000000",
        "2026-01-03 00:00:00",
    )
    .unwrap();

    // Membership partition (id-insensitive) vs base_10 membership.csv.
    let got_rows: Vec<(String, String)> = session
        .query_strings(&format!(
            "select entity_id, record_key from {}",
            er_cli::ENTITY_MEMBERSHIP
        ))
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let got = partition(&got_rows);

    let membership =
        std::fs::read_to_string(repo_fixture("base_10/expected/base/membership.csv")).unwrap();
    let mut want_rows: Vec<(String, String)> = Vec::new();
    for line in membership.lines().skip(1).filter(|l| !l.is_empty()) {
        // persona_id, source_system, source_record_id, entity_label
        let f: Vec<&str> = line.split(',').collect();
        want_rows.push((f[3].to_string(), format!("{}:{}", f[1], f[2])));
    }
    let want = partition(&want_rows);
    assert_eq!(got.len(), 10, "base_10 resolves to 10 entities in the lake");
    assert_eq!(
        got, want,
        "lake entity_membership partition differs from golden"
    );
    // The report the run page reads (#1526) describes the same partition the
    // lake holds: no `never` assertions here, so nothing was cut.
    assert_eq!(report.entities, got.len(), "{report:?}");
    assert_eq!(report.records, got_rows.len(), "{report:?}");
    assert_eq!(
        report.multi_record_entities,
        got.iter().filter(|members| members.len() > 1).count(),
        "{report:?}"
    );
    assert_eq!(report.links_cut, 0, "{report:?}");
    assert!(
        report.links >= report.records - report.entities,
        "{report:?}"
    );

    // The distributions the app draws (#1523) describe the same partition and
    // the same scores: every entity counted once by its size, and every
    // active pair once in the histogram.
    let snapshot = session.latest_snapshot_version().unwrap();
    let sizes = er_entities::entity_membership::read::cluster_sizes(session.connection(), snapshot)
        .unwrap();
    let by_size: Vec<(i64, i64)> = sizes
        .iter()
        .map(|r| (r.size.unwrap(), r.entities.unwrap()))
        .collect();
    assert_eq!(
        by_size.iter().map(|(_, n)| n).sum::<i64>(),
        i64::try_from(got.len()).unwrap(),
        "{by_size:?}"
    );
    assert_eq!(
        by_size.iter().map(|(size, n)| size * n).sum::<i64>(),
        i64::try_from(got_rows.len()).unwrap(),
        "{by_size:?}"
    );
    let histogram =
        er_entities::match_score::read::score_histogram(session.connection(), snapshot).unwrap();
    assert!(
        histogram
            .iter()
            .all(|r| (0..100).contains(&r.bucket.unwrap())),
        "every bucket in [0, 99]"
    );
    assert_eq!(
        histogram.iter().map(|r| r.pairs.unwrap()).sum::<i64>(),
        i64::try_from(active_scores(&session).len()).unwrap(),
        "one count per active pair"
    );

    // Event profiles (per-entity {event_type: count}) vs events.csv.
    let mut got_events: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for r in session
        .query_strings(&format!(
            "select entity_id, event_type from {}",
            er_cli::ENTITY_EVENTS
        ))
        .unwrap()
    {
        *got_events
            .entry(r[0].clone())
            .or_default()
            .entry(r[1].clone())
            .or_default() += 1;
    }
    let mut got_profiles: Vec<Vec<(String, usize)>> = got_events
        .into_values()
        .map(|m| m.into_iter().collect())
        .collect();
    got_profiles.sort();

    let events = std::fs::read_to_string(repo_fixture("base_10/expected/base/events.csv")).unwrap();
    let mut want_events: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for line in events.lines().skip(1).filter(|l| !l.is_empty()) {
        // entity_label, event_type, count
        let f: Vec<&str> = line.split(',').collect();
        want_events
            .entry(f[0].to_string())
            .or_default()
            .insert(f[1].to_string(), f[2].parse().unwrap());
    }
    let mut want_profiles: Vec<Vec<(String, usize)>> = want_events
        .into_values()
        .map(|m| m.into_iter().collect())
        .collect();
    want_profiles.sort();

    assert_eq!(
        got_profiles, want_profiles,
        "lake entity_events differ from golden"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// golden.csv attribute columns (entity id dropped), in file order.
const GOLDEN_COLUMNS: [&str; 13] = [
    "given_name",
    "family_name",
    "email",
    "phone_e164",
    "addr_number",
    "addr_street",
    "addr_unit",
    "addr_city",
    "addr_region",
    "addr_postal",
    "birth_date",
    "metadata",
    "survivorship_version",
];

#[test]
fn golden_through_ducklake_matches_golden() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("golden");
    match_model(&session);
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNRECON0000000000000000",
        "2026-01-03 00:00:00",
    )
    .unwrap();
    er_cli::run_golden(&session, &config, "2026-01-03 00:00:00").unwrap();

    // golden_lineage by entity signature {attribute, record_key, rule}.
    let mut got_lineage: BTreeMap<String, BTreeSet<(String, String, String)>> = BTreeMap::new();
    for r in session
        .query_strings(&format!(
            "select entity_id, attribute, record_key, rule from {}",
            er_cli::GOLDEN_LINEAGE
        ))
        .unwrap()
    {
        got_lineage.entry(r[0].clone()).or_default().insert((
            r[1].clone(),
            r[2].clone(),
            r[3].clone(),
        ));
    }
    let got_lineage_set: BTreeSet<BTreeSet<(String, String, String)>> =
        got_lineage.into_values().collect();

    let lineage =
        std::fs::read_to_string(repo_fixture("base_10/expected/base/lineage.csv")).unwrap();
    let mut want_lineage: BTreeMap<String, BTreeSet<(String, String, String)>> = BTreeMap::new();
    for line in lineage.lines().skip(1).filter(|l| !l.is_empty()) {
        // entity_label, attribute, record_key, source_system, source_record_id, rule, ver
        let f: Vec<&str> = line.split(',').collect();
        want_lineage.entry(f[0].to_string()).or_default().insert((
            f[1].to_string(),
            f[2].to_string(),
            f[5].to_string(),
        ));
    }
    let want_lineage_set: BTreeSet<BTreeSet<(String, String, String)>> =
        want_lineage.into_values().collect();
    assert_eq!(
        got_lineage_set.len(),
        10,
        "golden_lineage covers 10 entities"
    );
    assert_eq!(
        got_lineage_set, want_lineage_set,
        "lake golden_lineage differs from golden"
    );

    // golden_records attribute columns (id dropped) vs golden.csv, in SQL (NULL/JSON).
    let golden_path = repo_fixture("base_10/expected/base/golden.csv").replace('\'', "''");
    let cols_decl = GOLDEN_COLUMNS
        .iter()
        .map(|c| format!("'{c}': 'VARCHAR'"))
        .collect::<Vec<_>>()
        .join(", ");
    session
        .execute_batch(&format!(
            "create temp table golden_expected as select * from read_csv('{golden_path}', \
             header = true, nullstr = '\\N', columns = {{'entity_label': 'VARCHAR', {cols_decl}}})"
        ))
        .unwrap();
    let projection = GOLDEN_COLUMNS
        .iter()
        .map(|c| format!("cast({c} as varchar) as {c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let cols = GOLDEN_COLUMNS.join(", ");
    let diff = session
        .count(&format!(
            "((select {projection} from {gr} except select {cols} from golden_expected) \
              union all \
              (select {cols} from golden_expected except select {projection} from {gr}))",
            gr = er_cli::GOLDEN_RECORDS,
        ))
        .unwrap();
    assert_eq!(
        diff, 0,
        "{diff} lake golden_records rows differ from golden.csv"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// #1616 acceptance: the survivorship preview agrees with the golden stage for
/// the same entities. base_10 is resolved and assembled under its config; a
/// draft reverses the sources' trust and ranks given names by length; the
/// preview's "current" side must equal the golden records the stage wrote, and
/// its "proposed" side must equal what the stage writes once it runs under the
/// draft — values, winning sources and deciding rules alike.
#[test]
fn the_survivorship_preview_agrees_with_the_golden_stage() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("survivorship_preview");
    match_model(&session);
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNSPREVIEW0000000000000",
        "2026-01-03 00:00:00",
    )
    .unwrap();
    er_cli::run_golden(&session, &config, "2026-01-03 00:00:00").unwrap();

    let mut draft = config.clone();
    let names: Vec<String> = draft.sources.keys().cloned().collect();
    let count = i64::try_from(names.len()).unwrap();
    for (i, name) in names.iter().enumerate() {
        draft.sources.get_mut(name).unwrap().priority_rank = count - i64::try_from(i).unwrap();
    }
    draft.survivorship.insert(
        "given_name".to_string(),
        vec!["longest".to_string(), "record_key ASC".to_string()],
    );

    let snapshot = session.latest_snapshot_version().unwrap();
    let preview = er_cli::survivorship_preview::preview_survivorship(
        &session,
        snapshot,
        &config,
        &draft,
        &[],
        50,
    )
    .unwrap();
    assert!(
        !preview.entities.is_empty(),
        "base_10 has multi-record entities to preview"
    );
    assert!(
        preview.entities.iter().all(|e| e.members > 1),
        "a sample is spent only on entities with a choice to make"
    );
    assert!(
        preview
            .entities
            .iter()
            .any(er_cli::survivorship_preview::PreviewEntity::changed),
        "reversing the source trust moves at least one golden value"
    );

    let golden = |entity: &str, column: &str| -> Option<String> {
        let rows = session
            .query_strings(&format!(
                "select cast({column} as varchar) from {gr} where id = '{entity}'",
                gr = er_cli::GOLDEN_RECORDS,
            ))
            .unwrap();
        rows.first()
            .and_then(|r| r.first())
            .filter(|v| v.as_str() != "NULL")
            .cloned()
    };
    let decided = |entity: &str, attribute: &str| -> (Option<String>, Option<String>) {
        let rows = session
            .query_strings(&format!(
                "select source_system, rule from {gl} \
                 where entity_id = '{entity}' and attribute = '{attribute}'",
                gl = er_cli::GOLDEN_LINEAGE,
            ))
            .unwrap();
        rows.first()
            .map_or((None, None), |r| (Some(r[0].clone()), Some(r[1].clone())))
    };

    for entity in &preview.entities {
        for field in &entity.fields {
            assert_eq!(
                field.current_value,
                golden(&entity.entity_id, &field.column),
                "current {} of {} is what the golden stage wrote",
                field.column,
                entity.entity_id
            );
        }
    }
    // The stage, under the draft.
    er_cli::run_golden(&session, &draft, "2026-01-04 00:00:00").unwrap();
    for entity in &preview.entities {
        for field in &entity.fields {
            assert_eq!(
                field.proposed_value,
                golden(&entity.entity_id, &field.column),
                "proposed {} of {} is what the golden stage writes under the draft",
                field.column,
                entity.entity_id
            );
            let (source, rule) = decided(&entity.entity_id, &field.attribute);
            assert_eq!(field.proposed_source, source, "{field:?}");
            assert_eq!(field.proposed_rule, rule, "{field:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// PR 1.6b through the lake: a `combined_list` (Bucket B) survivorship chain
/// SYNTHESIZES an attribute's golden value by unioning every member's distinct
/// value, rather than electing one record's. Exercises the records-assembly
/// correlated-aggregate path end to end (the decision + multi-value correctness
/// are unit-tested in er-golden). base_10 is resolved, then `email`'s chain is
/// overridden to `combined_list` and golden re-assembled; the golden email of the
/// largest entity must equal its members' sorted distinct non-empty emails.
#[test]
fn combined_list_survivorship_synthesizes_golden_value_through_ducklake() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("combinedlist");
    match_model(&session);
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNCL0000000000000000000",
        "2026-01-03 00:00:00",
    )
    .unwrap();

    // Override email survivorship to the Bucket B combined_list rule, re-assemble.
    let mut cfg = config.clone();
    cfg.survivorship
        .insert("email".to_string(), vec!["combined_list".to_string()]);
    er_cli::run_golden(&session, &cfg, "2026-01-03 00:00:00").unwrap();

    // The entity with the most distinct non-empty member emails (base_10's E1 has
    // four members) — guarantees the union path is exercised.
    let pick = session
        .query_strings(&format!(
            "select m.entity_id from {std} r \
               join {mem} m on m.record_key = r.record_key \
             where r.email is not null and r.email <> '' \
             group by m.entity_id \
             order by count(distinct r.email) desc, m.entity_id asc limit 1",
            std = er_cli::INT_STD_RECORDS,
            mem = er_cli::ENTITY_MEMBERSHIP,
        ))
        .unwrap();
    let entity = pick[0][0].clone();

    let expected: String = session
        .query_strings(&format!(
            "select distinct r.email from {std} r \
               join {mem} m on m.record_key = r.record_key \
             where m.entity_id = '{entity}' and r.email is not null and r.email <> '' \
             order by r.email",
            std = er_cli::INT_STD_RECORDS,
            mem = er_cli::ENTITY_MEMBERSHIP,
        ))
        .unwrap()
        .iter()
        .map(|r| r[0].clone())
        .collect::<Vec<_>>()
        .join("; ");
    assert!(
        !expected.is_empty(),
        "the chosen entity should carry an email"
    );

    let got = session
        .query_strings(&format!(
            "select email from {gr} where id = '{entity}'",
            gr = er_cli::GOLDEN_RECORDS,
        ))
        .unwrap();
    assert_eq!(got.len(), 1, "one golden row for the entity");
    assert_eq!(
        got[0][0], expected,
        "combined_list golden email should union the members' distinct emails"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn incremental_merge_through_ducklake_matches_golden() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    // run_reconcile reads prior entity_membership from the lake, so resolving a
    // second delivery against the first IS the incremental flow — no extra code.
    let (session, config, tmp) = open_seeded_lake("incmerge");

    let base = resolve_phase_through_lake(
        &session,
        &config,
        "merge_scenario",
        "base",
        "01BATCHMERGEBASE0000000000",
        "2026-01-01 00:00:00",
    );
    assert_eq!(
        base,
        membership_golden("merge_scenario", "base"),
        "base membership differs"
    );
    assert_eq!(base.len(), 2, "merge_scenario base resolves to 2 entities");

    let batch = resolve_phase_through_lake(
        &session,
        &config,
        "merge_scenario",
        "batch",
        "01BATCHMERGEBATCH000000000",
        "2026-06-01 12:00:00",
    );
    assert_eq!(
        batch,
        membership_golden("merge_scenario", "batch"),
        "batch membership differs"
    );
    assert_eq!(
        batch.len(),
        1,
        "the bridging record merges them into 1 entity"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// THE equivalence gate: an incremental batch must land the corpus in exactly
/// the state a full re-run over base ∪ batch would.
///
/// This is DesignDoc §4.5.6's INV-EQ and T-INC-3, and it is the only thing that
/// makes incremental mode safe to default to. The `incremental_batch` fixture
/// was committed for this test and had no consumer: its six batch records carry
/// declared roles (`attribution.csv`) — three join an existing entity, two form
/// a new entity between themselves, one bridges two existing entities — chosen
/// so that an implementation can fail each way distinguishably.
///
/// Two universes, same inputs, different route: A ingests the batch and scores
/// it incrementally; B scores the union from scratch. Both the active scores
/// (bit-exact probabilities, not a tolerance) and the resulting partition must
/// agree, and the partition must equal the fixture's ground truth so that "the
/// two paths agree" cannot be satisfied by both being wrong.
#[test]
fn an_incremental_batch_lands_where_a_full_rerun_would() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let truth = membership_golden("incremental_batch", "batch");

    // Universe A — base, then the batch INCREMENTALLY.
    let (sa, config, tmp_a) = open_seeded_lake("inc_eq_a");
    run_all_phase(
        &sa,
        &config,
        "incremental_batch",
        "base",
        "01INCEQA000000000000BASE000",
        "2026-01-01 00:00:00",
        "full",
    );
    run_all_phase(
        &sa,
        &config,
        "incremental_batch",
        "batch",
        "01INCEQA00000000000BATCH000",
        "2026-06-01 00:00:00",
        "incremental",
    );
    let scores_a = active_scores(&sa);
    let partition_a = partition(&membership_rows(&sa));

    // Universe B — the same corpus, scored whole.
    let (sb, _, tmp_b) = open_seeded_lake("inc_eq_b");
    run_all_phase(
        &sb,
        &config,
        "incremental_batch",
        "base",
        "01INCEQB000000000000BASE000",
        "2026-01-01 00:00:00",
        "full",
    );
    run_all_phase(
        &sb,
        &config,
        "incremental_batch",
        "batch",
        "01INCEQB00000000000BATCH000",
        "2026-06-01 00:00:00",
        "full",
    );
    let scores_b = active_scores(&sb);
    let partition_b = partition(&membership_rows(&sb));

    assert!(
        !scores_b.is_empty(),
        "precondition: the full run scored something"
    );
    // Compare the pair SETS first: a missing pair and a mis-scored pair are
    // different bugs and the key-set diff names which one happened.
    let keys_a: BTreeSet<_> = scores_a.keys().collect();
    let keys_b: BTreeSet<_> = scores_b.keys().collect();
    assert_eq!(
        keys_a,
        keys_b,
        "incremental and full disagree on WHICH pairs are scored; \
         only-incremental={:?} only-full={:?}",
        keys_a.difference(&keys_b).collect::<Vec<_>>(),
        keys_b.difference(&keys_a).collect::<Vec<_>>(),
    );
    assert_eq!(
        scores_a, scores_b,
        "incremental and full agree on the pairs but not their probabilities"
    );
    assert_eq!(
        partition_a, partition_b,
        "incremental and full produce different entities"
    );
    assert_eq!(
        partition_a, truth,
        "both paths agree, but neither matches the fixture's ground truth"
    );

    let _ = std::fs::remove_dir_all(&tmp_a);
    let _ = std::fs::remove_dir_all(&tmp_b);
}

/// A borrowed column reaches the engine's input, and nothing is dropped doing
/// it (E11a).
///
/// The feature exists because two "J. Smith" records are indistinguishable
/// until you notice one works at Acme and the other does not — and the employer
/// is on neither record, it is on the record their key points at.
///
/// The property this asserts beyond "the column appears" is the one that could
/// lose data: the join is LEFT, so a record whose key points at nothing is
/// still in the corpus. An inner join would drop it, which changes the
/// PARTITION rather than just a comparison — and would look like the engine
/// simply never saw those records.
#[test]
fn a_borrowed_column_reaches_the_engine_and_drops_no_record() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("related_widen");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01RELATED0000000000000BASE",
        "2026-01-01 00:00:00",
        "full",
    );

    let rows = |sql: &str| -> i64 { session.query_strings(sql).unwrap()[0][0].parse().unwrap() };
    let corpus = rows("select count(*) from lake.main.int_std_records");
    assert!(corpus > 0, "precondition: the corpus has records");

    // Declare a feature pointing at a source whose ids NOTHING references, so
    // every join misses. That is the hostile case for a LEFT join and the one
    // an inner join would fail: the widened corpus must still hold every
    // record.
    let mut widened_config = config.clone();
    widened_config
        .features
        .related
        .push(er_config::RelatedFeature {
            prefix: "employer".to_string(),
            key_column: "employer_id".to_string(),
            target_source: "crm".to_string(),
            attributes: vec!["given_name".to_string(), "addr_city".to_string()],
        });
    let sql = er_cli::related::widen_sql(&widened_config, er_cli::INT_STD_RECORDS)
        .expect("a feature is declared");
    session
        .execute_batch(&format!("create or replace temp table __w as {sql}"))
        .unwrap();

    assert_eq!(
        rows("select count(*) from __w"),
        corpus,
        "the LEFT join must keep every record even when its key matches \
         nothing; an inner join here would change the partition, not just a \
         comparison"
    );
    // And the borrowed columns exist, by the names a comparison would use.
    let columns: Vec<String> = session
        .query_strings(
            "select column_name from information_schema.columns \
             where table_name = '__w' order by column_name",
        )
        .unwrap()
        .into_iter()
        .map(|r| r[0].clone())
        .collect();
    for expected in ["employer_given_name", "employer_addr_city"] {
        assert!(
            columns.iter().any(|c| c == expected),
            "borrowed column {expected} missing from {columns:?}"
        );
    }
    // Every standardized column survives: the widening is additive, and a
    // comparison naming any existing column must keep working.
    for expected in ["record_key", "given_name", "email", "metadata"] {
        assert!(
            columns.iter().any(|c| c == expected),
            "standardized column {expected} was lost by the widening"
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

/// Resolving the corpus one segment at a time must land exactly where one full
/// run would (#54).
///
/// This is the answer to "my corpus is too big for one run", and the whole
/// question is whether splitting the WORK can avoid splitting the DATA. The
/// fixture makes the difference impossible to fake: base_10's duplicates are all
/// **cross-source** by construction, so segmenting on `source_system` means
/// every single duplicate spans two segments. An implementation that filtered
/// the corpus to the segment — the obvious reading of "scope a run" — would find
/// no duplicates at all and this test would collapse.
///
/// Run with no new data on purpose. Each pass therefore has to invalidate its
/// slice's scores and rebuild them from the whole corpus, so the test is an
/// exact round-trip: three passes over a corpus that has not changed must leave
/// `match_scores` bit-identical to what the full run wrote.
#[test]
fn resolving_each_segment_in_turn_lands_where_one_full_run_would() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, mut config, tmp) = open_seeded_lake("seg_cover");
    // Declared in code rather than in the committed fixture so `config_hash`
    // and the config golden stay untouched; the YAML parse path has its own
    // test in er-config.
    for source in ["crm", "billing", "webforms"] {
        config
            .segments
            .insert(source.to_string(), format!("source_system = '{source}'"));
    }

    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01SEGCOVER0000000000BASE000",
        "2026-01-01 00:00:00",
        "full",
    );
    let full_scores = active_scores(&session);
    let full_partition = partition(&membership_rows(&session));

    // The premise, in both directions. Most base_10 duplicates span two sources
    // — so an implementation that filtered the corpus down to the segment would
    // lose them, and this test would collapse rather than pass. A couple are
    // within one source, so the within-slice pass is exercised too. Asserting
    // both keeps the test honest if the fixture ever changes shape.
    let same_source: Vec<_> = full_scores
        .keys()
        .filter(|(a, b)| a.split(':').next() == b.split(':').next())
        .collect();
    let cross_source = full_scores.len() - same_source.len();
    assert!(
        cross_source >= 15,
        "premise: most pairs must cross a segment boundary (found {cross_source} \
         of {})",
        full_scores.len()
    );
    assert!(
        !same_source.is_empty(),
        "premise: at least one pair must sit inside one segment, so the \
         within-slice pass is covered too"
    );

    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    for (i, source) in ["crm", "billing", "webforms"].iter().enumerate() {
        let delta = er_cli::run_match_segment(
            &session,
            &config,
            &er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            config.thresholds.review_low,
            &format!("01SEGCOVER00000000000SEG{i:03}"),
            "2026-03-01 00:00:00",
            &config.segments[*source],
        )
        .unwrap();
        assert_eq!(delta.mode, "incremental", "{:?}", delta.full_reason);
        assert_eq!(
            delta.scope_predicate.as_deref(),
            Some(config.segments[*source].as_str()),
            "the pass should report the scope it ran under"
        );
        // The slice really was the unit of work: fewer records than the corpus,
        // and more than none.
        assert!(
            delta.delta_records > 0 && delta.delta_records < delta.corpus_records,
            "segment {source} scored {}/{} records",
            delta.delta_records,
            delta.corpus_records
        );
        assert!(
            delta.invalidated_scores > 0,
            "segment {source} should have superseded its own slice's scores"
        );
    }

    er_cli::run_reconcile(
        &session,
        &config,
        "01SEGCOVER0000000000RECON00",
        "2026-03-01 00:00:00",
    )
    .unwrap();

    let segmented = active_scores(&session);
    let keys_full: BTreeSet<_> = full_scores.keys().collect();
    let keys_seg: BTreeSet<_> = segmented.keys().collect();
    assert_eq!(
        keys_seg,
        keys_full,
        "covering the corpus by segment lost or invented pairs; \
         only-segmented={:?} only-full={:?}",
        keys_seg.difference(&keys_full).collect::<Vec<_>>(),
        keys_full.difference(&keys_seg).collect::<Vec<_>>(),
    );
    assert_eq!(
        segmented, full_scores,
        "the same pairs, but scored differently"
    );
    assert_eq!(
        partition(&membership_rows(&session)),
        full_partition,
        "segment-by-segment resolution produced different entities"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The incremental pass must be CHEAPER, and both of its passes must be live.
///
/// Equivalence alone is satisfiable by a pass that quietly re-scores everything,
/// which is the most likely way for this feature to rot: it would stay green
/// forever while delivering nothing. So assert the delta directly — six records
/// scored out of twenty-nine — and assert that the new-vs-new pass found the
/// pair the fixture built for it. `attribution.csv` names which records that is,
/// and names the pass that MUST discover each, so the fixture decides what this
/// test asserts rather than the implementation.
#[test]
fn an_incremental_pass_scores_only_the_batch_and_still_finds_new_vs_new_pairs() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("inc_delta");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01INCDELTA0000000000BASE000",
        "2026-01-01 00:00:00",
        "full",
    );

    // Deliver the batch, then run the match pass directly so its report is
    // observable (run_all logs it; a test needs the value).
    for source in ["crm", "billing", "webforms"] {
        if let Ok(csv) = std::fs::read_to_string(repo_fixture(&format!(
            "incremental_batch/batch/{source}.csv"
        ))) {
            er_cli::run_ingest(
                &session,
                &config,
                source,
                &csv,
                "01INCDELTA000000000BATCH000",
                "2026-06-01 00:00:00",
                false,
            )
            .unwrap();
        }
    }
    er_cli::run_standardize(&session, &config, "2026-06-01 00:00:00").unwrap();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let delta = er_cli::run_match_incremental(
        &session,
        &config,
        &er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "v0001",
            tf_snapshot_id: "01JWMDTFSNAP00000000000001",
        },
        config.thresholds.review_low,
        "01INCDELTA000000000BATCH000",
        "2026-06-01 00:00:00",
    )
    .unwrap();

    let attribution = std::fs::read_to_string(repo_fixture("incremental_batch/attribution.csv"))
        .expect("the fixture declares each batch record's role and pass");
    let batch_keys: Vec<&str> = attribution
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| l.split(',').next().unwrap())
        .collect();

    assert_eq!(delta.mode, "incremental", "{:?}", delta.full_reason);
    assert_eq!(
        delta.delta_records,
        batch_keys.len(),
        "exactly the batch should have been scored, not the corpus"
    );
    assert!(
        delta.corpus_records > delta.delta_records * 2,
        "the corpus ({}) should dwarf the delta ({}) or this proves nothing",
        delta.corpus_records,
        delta.delta_records
    );

    // Pass 2 coverage: the records the fixture marks `pass2` match each other
    // and nothing in the base corpus, so they are reachable ONLY by scoring the
    // delta against itself. If pass 2 were dropped, everything above would still
    // pass and these two records would silently become two entities.
    let pass2: Vec<&str> = attribution
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .filter(|l| l.ends_with(",pass2"))
        .map(|l| l.split(',').next().unwrap())
        .collect();
    assert_eq!(pass2.len(), 2, "the fixture declares one new-vs-new pair");
    let scored = active_scores(&session);
    let (a, b) = (pass2[0].min(pass2[1]), pass2[0].max(pass2[1]));
    assert!(
        scored.contains_key(&(a.to_string(), b.to_string())),
        "the new-vs-new pair ({a}, {b}) that attribution.csv marks `pass2` was \
         never scored — predict_within over the delta is not running. Scored \
         pairs touching them: {:?}",
        scored
            .keys()
            .filter(|(x, y)| [a, b].contains(&x.as_str()) || [a, b].contains(&y.as_str()))
            .collect::<Vec<_>>()
    );

    er_cli::run_reconcile(
        &session,
        &config,
        "01INCDELTA000000000BATCH000",
        "2026-06-01 00:00:00",
    )
    .unwrap();
    let partition_now = partition(&membership_rows(&session));
    assert!(
        partition_now
            .iter()
            .any(|c| c.contains(&a.to_string()) && c.contains(&b.to_string())),
        "the new-vs-new pair scored but did not end up in one entity"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A deleted record must leave its entity — and before this it could not.
///
/// `is_active` on `match_scores` was written `true` and never `false` by
/// anything in the workspace. Standardize drops a tombstoned record from the
/// corpus, but `run_reconcile` rebuilds its node universe from the node list
/// PLUS every surviving edge endpoint (its own comment says so, about
/// suppressions), so the deleted record's still-active scores dragged it back
/// into its old entity on every subsequent run. Deletion did not delete.
///
/// Both passes now deactivate what they are about to supersede before they
/// re-score, which is what makes `is_active` mean "the model currently says
/// this" rather than "the model said this once".
#[test]
fn a_deleted_record_stops_being_resurrected_by_its_own_stale_scores() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("inc_delete");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01INCDEL0000000000000BASE00",
        "2026-01-01 00:00:00",
        "full",
    );

    // Pick a record that shares an entity with others, so its removal is
    // observable as the entity shrinking rather than disappearing.
    let before = partition(&membership_rows(&session));
    let victim = before
        .iter()
        .find(|c| c.len() >= 2)
        .map(|c| c.iter().next().unwrap().clone())
        .expect("the base corpus has a multi-record entity");
    let (source, record_id) = victim.split_once(':').unwrap();

    // A full refresh of that source WITHOUT the victim row tombstones it, which
    // is how deletion reaches the lake (S4.1.1).
    let csv = std::fs::read_to_string(repo_fixture(&format!(
        "incremental_batch/base/{source}.csv"
    )))
    .unwrap();
    let mut kept: Vec<&str> = csv.lines().take(1).collect();
    kept.extend(
        csv.lines()
            .skip(1)
            .filter(|l| !l.is_empty() && !l.starts_with(&format!("{record_id},"))),
    );
    assert_eq!(
        kept.len(),
        csv.lines().filter(|l| !l.is_empty()).count() - 1,
        "the victim row must actually have been removed from the delivery"
    );
    er_cli::run_ingest(
        &session,
        &config,
        source,
        &format!("{}\n", kept.join("\n")),
        "01INCDEL000000000000DEL000",
        "2026-06-01 00:00:00",
        true,
    )
    .unwrap();
    er_cli::run_standardize(&session, &config, "2026-06-01 00:00:00").unwrap();
    // Precondition: the tombstone really did remove it from the matched corpus.
    // Without this, a failure below cannot be told apart from "the delivery was
    // never tombstoned in the first place".
    let corpus: BTreeSet<String> = session
        .query_strings(&format!(
            "select record_key from {}",
            er_cli::INT_STD_RECORDS
        ))
        .unwrap()
        .into_iter()
        .map(|r| r[0].clone())
        .collect();
    assert!(
        !corpus.contains(&victim),
        "precondition: the tombstoned record {victim} should be out of the \
         standardized corpus"
    );

    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let delta = er_cli::run_match_incremental(
        &session,
        &config,
        &er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "v0001",
            tf_snapshot_id: "01JWMDTFSNAP00000000000001",
        },
        config.thresholds.review_low,
        "01INCDEL000000000000DEL000",
        "2026-06-01 00:00:00",
    )
    .unwrap();
    assert!(
        delta.invalidated_scores > 0,
        "the deleted record's scores should have been invalidated"
    );
    er_cli::run_reconcile(
        &session,
        &config,
        "01INCDEL000000000000DEL000",
        "2026-06-01 00:00:00",
    )
    .unwrap();

    let after = partition(&membership_rows(&session));
    assert!(
        !after.iter().any(|c| c.contains(&victim)),
        "the deleted record {victim} is still a member of an entity: {after:?}"
    );
    // And its former partners are still clustered together, so the invalidation
    // removed the deleted record's edges and not every edge it touched.
    let partners: BTreeSet<String> = before
        .iter()
        .find(|c| c.contains(&victim))
        .unwrap()
        .iter()
        .filter(|k| **k != victim)
        .cloned()
        .collect();
    assert!(
        after.iter().any(|c| partners.is_subset(c)),
        "deleting {victim} also broke up its entity's surviving members \
         {partners:?}: {after:?}"
    );

    // D2: the departure is attributed, and nothing was ALLOCATED for it.
    //
    // Before D2 the plan's orphan rule gave this deleted record a brand-new
    // singleton entity with a `created` event, and the membership prune then
    // emptied it — so the lake held an ACTIVE entity with zero members that the
    // ledger announced as created. Deletion did not delete; it allocated.
    let events = session
        .query_strings(&format!(
            "select entity_id, event_type, details from {} \
             where run_id = '01INCDEL000000000000DEL000' order by seq",
            er_cli::ENTITY_EVENTS
        ))
        .unwrap();
    assert!(
        !events.iter().any(|e| e[1] == "created"),
        "deleting a record must not CREATE an entity: {events:?}"
    );
    let removed: Vec<&Vec<String>> = events.iter().filter(|e| e[1] == "member_removed").collect();
    assert_eq!(
        removed.len(),
        1,
        "exactly one entity lost the deleted record: {events:?}"
    );
    assert!(
        removed[0][2].contains(&victim),
        "the removal must name the record that left: {:?}",
        removed[0]
    );
    // `departed`, not `recluster`. The two are different facts to anyone reading
    // the ledger — the model changing its mind versus the record being gone —
    // and `recluster` was the only cause that existed, so every deletion
    // arrived mislabelled.
    assert!(
        removed[0][2].contains("\"cause\":\"departed\""),
        "a deletion is a departure, not a recluster: {:?}",
        removed[0]
    );
    // ...and it is attributed to the entity the record was actually in.
    let was_in = before
        .iter()
        .find(|c| c.contains(&victim))
        .expect("the victim had an entity");
    let surviving = session
        .query_strings(&format!(
            "select entity_id from {} where record_key = '{}'",
            er_cli::ENTITY_MEMBERSHIP,
            was_in.iter().find(|k| **k != victim).unwrap()
        ))
        .unwrap();
    assert_eq!(
        removed[0][0], surviving[0][0],
        "the removal is attributed to the entity the record left, not a new one"
    );

    // No entity is left active with nobody in it.
    let orphans = session
        .query_strings(
            "select e.id, e.status from lake.main.entities e \
             left join lake.main.entity_membership m on m.entity_id = e.id \
             group by e.id, e.status having count(m.record_key) = 0 order by e.id",
        )
        .unwrap();
    assert!(
        orphans.iter().all(|o| o[1] == "retired"),
        "an entity with no members must be retired, not active: {orphans:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// An entity that loses its LAST member is retired, and says so.
///
/// The pure plan retires an entity whose members all moved within the
/// clustering; it cannot see one emptied by the membership prune, which runs
/// after it. So before D2 a single-record entity whose record was deleted kept
/// an `active` row with nothing in it — a tombstone the lifecycle never
/// recorded, and one that `GET /duplicates` and the entity count both still
/// believed in.
#[test]
fn an_entity_that_loses_every_member_is_retired() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("inc_retire");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01INCRET0000000000000BASE00",
        "2026-01-01 00:00:00",
        "full",
    );

    // A SINGLETON entity this time: its one record leaving empties it, which is
    // the case the plan cannot reach.
    let before = partition(&membership_rows(&session));
    let victim = before
        .iter()
        .find(|c| c.len() == 1)
        .map(|c| c.iter().next().unwrap().clone())
        .expect("the base corpus has a single-record entity");
    let entity_id = session
        .query_strings(&format!(
            "select entity_id from {} where record_key = '{victim}'",
            er_cli::ENTITY_MEMBERSHIP
        ))
        .unwrap()[0][0]
        .clone();
    let (source, record_id) = victim.split_once(':').unwrap();

    let csv = std::fs::read_to_string(repo_fixture(&format!(
        "incremental_batch/base/{source}.csv"
    )))
    .unwrap();
    let mut kept: Vec<&str> = csv.lines().take(1).collect();
    kept.extend(
        csv.lines()
            .skip(1)
            .filter(|l| !l.is_empty() && !l.starts_with(&format!("{record_id},"))),
    );
    assert_eq!(
        kept.len(),
        csv.lines().filter(|l| !l.is_empty()).count() - 1,
        "the victim row must actually have been removed from the delivery"
    );
    er_cli::run_ingest(
        &session,
        &config,
        source,
        &format!("{}\n", kept.join("\n")),
        "01INCRET000000000000DEL000",
        "2026-06-01 00:00:00",
        true,
    )
    .unwrap();
    er_cli::run_standardize(&session, &config, "2026-06-01 00:00:00").unwrap();
    er_cli::run_reconcile(
        &session,
        &config,
        "01INCRET000000000000DEL000",
        "2026-06-01 00:00:00",
    )
    .unwrap();

    let status = session
        .query_strings(&format!(
            "select status from lake.main.entities where id = '{entity_id}'"
        ))
        .unwrap();
    assert_eq!(
        status[0][0], "retired",
        "the entity that lost its only member is still {:?}",
        status[0][0]
    );
    let events = session
        .query_strings(&format!(
            "select entity_id, event_type, details from {} \
             where run_id = '01INCRET000000000000DEL000' order by seq",
            er_cli::ENTITY_EVENTS
        ))
        .unwrap();
    assert!(
        events
            .iter()
            .any(|e| e[0] == entity_id && e[1] == "retired"),
        "the retirement must be in the ledger, not only in the status column: {events:?}"
    );
    // And the departure names the record, so "why did this entity end" is
    // answerable from the ledger alone.
    assert!(
        events.iter().any(|e| e[1] == "member_removed"
            && e[2].contains(&victim)
            && e[2].contains("departed")),
        "the retirement must be preceded by the departure that caused it: {events:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// With nothing departed, D2 changes nothing — the INV-EQ obligation.
///
/// The `p_old` filter and the orphan sweep both run on every reconcile, so the
/// risk they carry is retiring or re-announcing something on a corpus that did
/// not change. A re-reconcile of an untouched corpus must therefore be a
/// no-op: same partition, no new events, no status moved.
#[test]
fn reconciling_an_unchanged_corpus_is_a_no_op() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("inc_noop");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01INCNOP0000000000000BASE00",
        "2026-01-01 00:00:00",
        "full",
    );
    let before = partition(&membership_rows(&session));
    let statuses_before = session
        .query_strings("select id, status, merged_into from lake.main.entities order by id")
        .unwrap();

    er_cli::run_reconcile(
        &session,
        &config,
        "01INCNOP000000000000AGAIN0",
        "2026-06-01 00:00:00",
    )
    .unwrap();

    assert_eq!(
        partition(&membership_rows(&session)),
        before,
        "re-reconciling an unchanged corpus moved the partition"
    );
    assert_eq!(
        session
            .query_strings("select id, status, merged_into from lake.main.entities order by id")
            .unwrap(),
        statuses_before,
        "re-reconciling an unchanged corpus changed an entity's lifecycle"
    );
    let events = session
        .query_strings(&format!(
            "select event_type, entity_id, details from {} \
             where run_id = '01INCNOP000000000000AGAIN0'",
            er_cli::ENTITY_EVENTS
        ))
        .unwrap();
    assert!(
        events.is_empty(),
        "a no-op reconcile announced {} event(s): {events:?}",
        events.len()
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn doctor_reports_an_empty_lake_as_not_ok() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    // A seeded-but-unrun lake has no pipeline relations yet.
    let (session, config, tmp) = open_seeded_lake("doctor_empty");
    let report = er_cli::doctor(&session, &config).unwrap();
    assert_eq!(report["ok"], false, "an unpopulated lake is not ok");
    assert_eq!(report["latest_run"], serde_json::Value::Null);
    assert!(
        report["relations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["present"] == false),
        "no relations exist before the first run"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// `entity_id -> record_key` membership, as a flat vec.
fn membership_rows(session: &Session) -> Vec<(String, String)> {
    session
        .query_strings(&format!(
            "select entity_id, record_key from {}",
            er_cli::ENTITY_MEMBERSHIP
        ))
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect()
}

/// A bare lake with base_10 fully resolved via `run_all` (writes the `runs`
/// ledger row that `run_correct` reads the model identity from).
fn run_all_base(tag: &str) -> (Session, Config, PathBuf) {
    let tmp = std::env::temp_dir().join(format!("er_cli_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let session = er_cli::open_lake(&catalog, &data_path).unwrap();
    let config = load_config_str(include_str!("fixtures/test.yaml")).unwrap();

    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("base_10/base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    er_cli::run_all(
        &session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon,
            ignore_words: &[],
            deliveries: &deliveries,
            model: &er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            run_id: "01RUNALLFULL0000000000000000",
            ingested_at: "2026-01-01 00:00:00",
            scored_at: "2026-01-02 00:00:00",
            run_at: "2026-01-03 00:00:00",
        },
    )
    .unwrap();
    (session, config, tmp)
}

/// Resolving an unsaved record must find the entity it belongs to, and write
/// nothing while doing it.
///
/// This is the online "resolve this record" capability — the thing that lets a
/// form or an ingestion pipeline ask "who is this?" *before* saving. Two
/// properties decide whether it is usable:
///
/// 1. It agrees with the batch path. A record that is obviously Robert Chen
///    must come back pointing at the entity the full run put Robert Chen in,
///    with a band the caller can branch on. If the online answer and the batch
///    answer can differ, neither can be trusted.
/// 2. It commits nothing. A read-only question must not mutate the lake, or the
///    act of asking changes the corpus.
#[test]
fn resolving_an_unsaved_record_finds_its_entity_and_writes_nothing() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = run_all_base("resolve");
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: std::path::Path::new(&tf_csv),
        model_version: "v0001",
        tf_snapshot_id: "01JWMDTFSNAP00000000000001",
    };
    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();

    // What the batch run decided about the record we are about to impersonate.
    let before = partition(&membership_rows(&session));
    let chen_entity: BTreeSet<String> = before
        .iter()
        .find(|c| c.contains("crm:C001"))
        .expect("base_10 resolves crm:C001 into an entity")
        .clone();
    assert!(
        chen_entity.len() > 1,
        "precondition: crm:C001 is in a multi-record entity"
    );

    let snapshot_before = session.latest_snapshot_version().unwrap();

    // A record that is plainly the same person as crm:C001 — the CRM source's
    // own column names, because the payload goes through the declared mapping.
    let payload = serde_json::json!({
        "crm_id": "LIVE-1",
        "first_name": "Robert",
        "last_name": "Chen",
        "email_address": "robert.chen@example.com",
        "phone": "(628) 555-0101",
        "street_address": "1420 Judah Street Apt 5",
        "city": "San Francisco",
        "state": "CA",
        "zip": "94107",
        "dob": "1985-03-14",
        "last_modified": "2026-01-01 00:00:00",
    });
    let result = er_cli::resolve_record(
        &session,
        &config,
        &model,
        "crm",
        &payload,
        er_cli::Dictionaries {
            lexicon: &lexicon,
            ignore_words: &[],
        },
        10,
    )
    .unwrap();

    assert_ne!(
        result.candidates.len(),
        0,
        "an obvious duplicate must produce candidates"
    );
    assert_eq!(
        result.decision,
        "auto_merge",
        "a record identical to an existing one should clear the auto-merge band, got {:?} at {:?}",
        result.decision,
        result.candidates.first().map(|c| c.match_probability)
    );

    // It agrees with the batch path: the top candidate belongs to the entity the
    // full run built for Robert Chen.
    let top = &result.candidates[0];
    assert!(
        chen_entity.contains(&top.record_key),
        "the top candidate ({}) should be a member of the Chen entity {chen_entity:?}",
        top.record_key
    );
    let entity_id = top
        .entity_id
        .as_deref()
        .expect("a reconciled record reports its entity");
    assert_ne!(entity_id, "");
    // Every candidate that is in the Chen entity reports the SAME entity id —
    // the caller is told one answer, not one per matching record.
    let ids: BTreeSet<&str> = result
        .candidates
        .iter()
        .filter(|c| chen_entity.contains(&c.record_key))
        .filter_map(|c| c.entity_id.as_deref())
        .collect();
    assert_eq!(
        ids.len(),
        1,
        "candidates inside one entity must all report that entity: {ids:?}"
    );
    // The evidence waterfall comes back, so a caller can explain its decision.
    assert!(
        top.evidence.is_object(),
        "the per-comparison evidence must be returned: {:?}",
        top.evidence
    );

    // Candidates are ordered best-first, which is what makes `[0]` meaningful.
    let probabilities: Vec<f64> = result
        .candidates
        .iter()
        .map(|c| c.match_probability)
        .collect();
    let mut sorted = probabilities.clone();
    sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
    assert_eq!(probabilities, sorted, "candidates must be best-first");

    // NOTHING WAS WRITTEN. The partition, the scored pairs and the snapshot are
    // all untouched, and no probe row leaked into the corpus.
    assert_eq!(
        partition(&membership_rows(&session)),
        before,
        "resolving must not change the partition"
    );
    assert_eq!(
        session.latest_snapshot_version().unwrap(),
        snapshot_before,
        "resolving must not advance the lake snapshot"
    );
    let probe_rows: i64 = session
        .query_strings(&format!(
            "select count(*) from {} where source_record_id like '%resolve%' \
             or source_record_id = 'LIVE-1'",
            er_cli::RAW_RECORDS
        ))
        .unwrap()[0][0]
        .parse()
        .unwrap();
    assert_eq!(probe_rows, 0, "the probe record must not reach raw_records");

    // A record that is nobody gets an honest rejection rather than a weak match.
    let stranger = serde_json::json!({
        "crm_id": "LIVE-2",
        "first_name": "Ingeborg",
        "last_name": "Zyzzyva",
        "email_address": "ingeborg.zyzzyva@elsewhere.example",
        "phone": "(907) 555-7788",
        "street_address": "9912 Tundra Road",
        "city": "Nome",
        "state": "AK",
        "zip": "99762",
        "dob": "1943-11-02",
        "last_modified": "2026-01-01 00:00:00",
    });
    let miss = er_cli::resolve_record(
        &session,
        &config,
        &model,
        "crm",
        &stranger,
        er_cli::Dictionaries {
            lexicon: &lexicon,
            ignore_words: &[],
        },
        10,
    )
    .unwrap();
    assert_eq!(
        miss.decision, "reject",
        "a record matching nobody must be rejected, not weakly matched: {:?}",
        miss.candidates
    );

    // An undeclared source is refused, naming the ones that exist.
    let err = er_cli::resolve_record(
        &session,
        &config,
        &model,
        "nosuch",
        &payload,
        er_cli::Dictionaries {
            lexicon: &lexicon,
            ignore_words: &[],
        },
        10,
    )
    .expect_err("an undeclared source cannot be resolved");
    let message = format!("{err:#}");
    assert!(
        message.contains("crm"),
        "the refusal should name the declared sources: {message}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The blocking estimate must agree with what a run actually generates.
///
/// This is the answer to the competitor's hard three-hour analysis cap, whose
/// documented workaround is "split your dataset with filters or raise the
/// confidence floor" — two guesses made blind. An estimate is only worth having
/// if it is the same number the run works through, so this asserts exactly
/// that: the cumulative candidate count equals the number of distinct pairs the
/// pipeline scores at threshold 0 over the same corpus.
#[test]
fn the_blocking_estimate_matches_what_a_run_actually_scores() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("blocking_estimate");
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let rules: Vec<String> = serde_json::from_str::<serde_json::Value>(&model_json).unwrap()
        ["blocking_rules_to_generate_predictions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            r.as_str().map_or_else(
                || r["blocking_rule"].as_str().unwrap().to_string(),
                str::to_string,
            )
        })
        .collect();
    assert_eq!(
        rules.len(),
        4,
        "base_10's model declares four blocking rules"
    );

    let estimate = er_cli::estimate_blocking(&session, &config, &model_json, &rules, 3).unwrap();

    // Blocking is a reduction: it must be cheaper than comparing everything.
    assert!(
        estimate.candidate_pairs < estimate.total_possible_pairs,
        "blocking must generate fewer pairs ({}) than the cartesian product ({})",
        estimate.candidate_pairs,
        estimate.total_possible_pairs
    );
    assert_ne!(estimate.candidate_pairs, 0, "and more than none");

    // Per-rule accounting: marginal counts sum to the cumulative total, and the
    // cumulative figure only ever grows.
    assert_eq!(estimate.per_rule.len(), rules.len());
    let marginal_sum: i64 = estimate.per_rule.iter().map(|r| r.marginal_pairs).sum();
    assert_eq!(
        marginal_sum, estimate.candidate_pairs,
        "the marginal counts must account for every candidate pair"
    );
    let mut previous = 0i64;
    for rule in &estimate.per_rule {
        // Non-DECREASING, not increasing: a rule may legitimately add nothing,
        // and saying so is the most actionable thing this estimate produces.
        assert!(
            rule.cumulative_pairs >= previous,
            "cumulative counts must be non-decreasing: {:?}",
            estimate.per_rule
        );
        assert!(rule.marginal_pairs >= 0);
        previous = rule.cumulative_pairs;
    }

    // base_10's own model carries a REDUNDANT rule, and the estimate finds it:
    // `birth_date || given_name` generates nothing the first three rules did not
    // already generate. That is precisely what a tenant needs told — it is
    // paying for a blocking pass that contributes no candidates — and it is
    // invisible without this breakdown. If a corpus change ever makes this rule
    // useful, this assertion is the thing that notices.
    let redundant: Vec<&str> = estimate
        .per_rule
        .iter()
        .filter(|r| r.marginal_pairs == 0)
        .map(|r| r.blocking_rule.as_str())
        .collect();
    assert_eq!(
        redundant.len(),
        1,
        "expected exactly one redundant rule over base_10: {:?}",
        estimate.per_rule
    );
    assert!(
        redundant[0].contains("birth_date"),
        "the redundant rule should be the dob/given-name one: {redundant:?}"
    );

    // Block breakdowns: EVERY rule is examined now, not just the first, and a
    // rule that cannot be broken down says so rather than looking examined.
    //
    // THE BUG THIS PINS: `pairs` used to be `count_l * count_r`, the raw
    // product, which is right for `link_only` and an overstatement for a dedupe
    // under `uid_l < uid_r`. base_10 is `dedupe_only`, so every block was
    // reported roughly twice its real size — in the UI, labelled "pairs", next
    // to the rule's genuine marginal count. A block can never hold more pairs
    // than the rule it belongs to generates, and that is the invariant that
    // catches it.
    assert!(
        estimate.per_rule.iter().any(|r| r.has_block_breakdown),
        "base_10's equi-join rules have block breakdowns: {:?}",
        estimate.per_rule
    );
    for block in &estimate.largest_blocks {
        let rule = estimate
            .per_rule
            .iter()
            .find(|r| r.match_key == block.match_key)
            .expect("every block names a rule in the estimate");
        assert!(
            rule.has_block_breakdown,
            "a block was reported for a rule marked as having no breakdown: {rule:?}"
        );
        assert!(
            block.pairs <= rule.marginal_pairs.max(rule.cumulative_pairs),
            "block {:?} claims {} pairs, more than its rule generates ({}) — this is \
             the n^2-for-dedupe bug",
            block.key_values,
            block.pairs,
            rule.cumulative_pairs
        );
        // And the figure is exactly C(rows, 2): the dedupe form, derived from
        // the block's own row count rather than from the raw product.
        assert_eq!(
            block.pairs,
            block.rows * (block.rows - 1) / 2,
            "a dedupe block's pairs are C(rows, 2); got {} for {} rows",
            block.pairs,
            block.rows
        );
    }

    // THE CLAIM: the estimate is the number the run works through. Scoring with
    // a zero threshold keeps every candidate pair the blocking produced, so the
    // count of distinct scored pairs is exactly what was estimated.
    er_cli::run_match(
        &session,
        &config,
        &er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&repo_fixture("model_test_v1.tf.csv")),
            model_version: "v0001",
            tf_snapshot_id: "01JWMDTFSNAP00000000000001",
        },
        0.0,
        "01RUNESTIMATE000000000000000",
        "2026-01-02 00:00:00",
    )
    .unwrap();
    let scored: i64 = session
        .query_strings(&format!(
            "select count(*) from {} where rec_a_key <> rec_b_key",
            er_cli::MATCH_SCORES
        ))
        .unwrap()[0][0]
        .parse()
        .unwrap();
    assert_eq!(
        estimate.candidate_pairs, scored,
        "the estimate ({}) must equal the pairs the run actually scored ({scored}) — an \
         estimate that does not match the work is worse than none",
        estimate.candidate_pairs
    );

    // The largest-block list names the keys that would dominate a run.
    //
    // `n_largest` is PER RULE now, not per estimate: every rule with a
    // breakdown contributes up to that many blocks, which is what makes the
    // list comparable across rules rather than a view of whichever rule
    // happened to be first.
    assert!(
        estimate.largest_blocks.len() <= 3 * rules.len(),
        "at most n_largest blocks per rule, got {} over {} rules",
        estimate.largest_blocks.len(),
        rules.len()
    );
    // Biggest-first WITHIN a rule. Across rules the list is grouped by rule, so
    // a global ordering would be the wrong claim — and asserting one would have
    // passed trivially while this fan-out was still single-rule.
    for entry in &estimate.per_rule {
        let mut last = i64::MAX;
        for block in estimate
            .largest_blocks
            .iter()
            .filter(|b| b.match_key == entry.match_key)
        {
            assert!(block.pairs > 0, "a reported block must contain pairs");
            assert!(block.rows > 1, "a block of one row generates no pairs");
            assert!(
                block.pairs <= last,
                "blocks of rule {} must come biggest-first",
                entry.match_key
            );
            last = block.pairs;
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A hard constraint must actually keep a pair out of scoring — and this test
/// also pins down exactly how far that goes.
///
/// base_10's first golden cluster is four records for one person (Robert /
/// Bobby / Bob Chen) that agree on phone, address and date of birth and differ
/// only in email. Declaring `veto: [email]` says "two different non-blank
/// emails are proof these are different people", and the conjunct it compiles
/// into every blocking rule means such a pair is **never generated as a
/// candidate and never scored**. That is what this asserts, by looking for the
/// pair in `match_scores`.
///
/// And since E3b it also holds over the PARTITION, which is the half this test
/// used to pin as a known limit. C001 and C009 are never compared to each other,
/// but both are compared to W001 — whose email is a `test@test.com` placeholder
/// that normalizes to NULL, so no veto applies to either pairing — and connected
/// components used to put all three in one entity. E3b feeds the declared veto
/// into reconcile as a synthetic `never`, so the `never_cut` fixpoint separates
/// them. Both halves are asserted here: the vetoed pair is absent from
/// `match_scores` (candidate-level, E3) AND the two are in different entities
/// (partition-level, E3b).
#[test]
fn a_declared_veto_keeps_a_pair_out_of_scoring_and_out_of_a_transitive_cluster() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    /// Resolve base_10 under a config, with the model compiled from that config.
    /// Returns the partition and the scored pairs.
    fn resolve_compiled(
        tag: &str,
        yaml: &str,
    ) -> (BTreeSet<BTreeSet<String>>, BTreeSet<(String, String)>) {
        let config = load_config_str(yaml).expect("the config loads");
        let compiled = er_compile::compile(&config).expect("the config compiles");
        let tmp = std::env::temp_dir().join(format!("er_cli_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("data")).unwrap();
        let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
        let data_path = tmp.join("data").to_string_lossy().into_owned();
        let session = er_cli::open_lake(&catalog, &data_path).unwrap();
        let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
            .lines()
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (a, b) = l.split_once(',').unwrap();
                (a.to_string(), b.to_string())
            })
            .collect();
        let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
            .iter()
            .map(|s| {
                (
                    (*s).to_string(),
                    std::fs::read_to_string(repo_fixture(&format!("base_10/base/{s}.csv")))
                        .unwrap(),
                )
            })
            .collect();
        let tf_csv = repo_fixture("model_test_v1.tf.csv");
        er_cli::run_all(
            &session,
            &config,
            &er_cli::PipelineInputs {
                mode: "full",
                rebuild_reason: None,
                segment: None,
                lexicon: &lexicon,
                ignore_words: &[],
                deliveries: &deliveries,
                model: &er_cli::MatchModel {
                    settings_json: &compiled.model_json,
                    tf_csv_path: std::path::Path::new(&tf_csv),
                    model_version: "v0001",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000001",
                },
                run_id: "01RUNALLFULL0000000000000000",
                ingested_at: "2026-01-01 00:00:00",
                scored_at: "2026-01-02 00:00:00",
                run_at: "2026-01-03 00:00:00",
            },
        )
        .unwrap();
        let partition = partition(&membership_rows(&session));
        let scored: BTreeSet<(String, String)> = session
            .query_strings(&format!(
                "select rec_a_key, rec_b_key from {}",
                er_cli::MATCH_SCORES
            ))
            .unwrap()
            .into_iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect();
        drop(session);
        let _ = std::fs::remove_dir_all(&tmp);
        (partition, scored)
    }

    let pair = ("crm:C001".to_string(), "crm:C009".to_string());
    let base_yaml = include_str!("fixtures/test.yaml");
    let (unconstrained, scored_before) = resolve_compiled("veto_off", base_yaml);
    assert!(
        scored_before.contains(&pair),
        "precondition: without the veto this pair IS scored"
    );
    assert!(
        unconstrained
            .iter()
            .any(|c| c.contains("crm:C001") && c.contains("crm:C009")),
        "precondition: without the veto these two Chen records resolve together"
    );

    // Declare the veto. Inserted as YAML so the whole config path runs.
    let vetoed_yaml = base_yaml.replace(
        "comparisons:\n",
        "constraints:\n  veto: [email]\n\ncomparisons:\n",
    );
    assert_ne!(
        vetoed_yaml, base_yaml,
        "the constraints block must be added"
    );
    let config = load_config_str(&vetoed_yaml).expect("the constrained config loads");
    assert_eq!(
        config.constraints.veto,
        vec!["email".to_string()],
        "the veto must survive config loading"
    );

    let (vetoed, scored_after) = resolve_compiled("veto_on", &vetoed_yaml);

    // THE GUARANTEE: the conflicting pair is never scored.
    assert!(
        !scored_after.contains(&pair),
        "a veto on email must keep two records with DIFFERENT non-blank emails out of scoring \
         entirely, but the pair was scored"
    );
    assert!(
        scored_after.len() < scored_before.len(),
        "a veto can only remove candidates: {} scored with the veto vs {} without",
        scored_after.len(),
        scored_before.len()
    );
    // A record whose email normalizes to NULL is still eligible — a veto refuses
    // a conflict, it does not require a value.
    assert!(
        scored_after
            .iter()
            .any(|(a, b)| a == "webforms:W001" || b == "webforms:W001"),
        "the placeholder-email record must remain a candidate: a veto tolerates a missing value"
    );

    // THE STRONGER GUARANTEE (E3b): the two are no longer co-clustered, even
    // though each still reaches the other through the NULL-email record. This is
    // the assertion the E3 version of this test asked its successor to make.
    assert!(
        !vetoed
            .iter()
            .any(|c| c.contains("crm:C001") && c.contains("crm:C009")),
        "a declared veto must hold over the partition, not just the pair: C001 and C009 are \
         still in one entity, so the synthetic `never` did not reach the never-cut fixpoint. \
         Partition: {vetoed:?}"
    );
    // And the separation is a CUT, not a disappearance: W001 keeps an entity, and
    // each vetoed record is still in one. A veto that emptied the cluster would
    // satisfy the assertion above for the wrong reason.
    for key in ["crm:C001", "crm:C009", "webforms:W001"] {
        assert!(
            vetoed.iter().any(|c| c.contains(key)),
            "{key} must still belong to an entity after the cut; partition: {vetoed:?}"
        );
    }

    // And a constraint changes how records group, never which records exist.
    let members = |p: &BTreeSet<BTreeSet<String>>| -> BTreeSet<String> {
        p.iter().flatten().cloned().collect()
    };
    assert_eq!(members(&vetoed), members(&unconstrained));
}

/// `required_match` is the stricter sibling: a pair is not a candidate unless
/// the named column is equal AND present on both sides. Declaring it on email
/// means only records with the same non-blank email can ever merge, which on
/// base_10 should collapse almost every cluster.
#[test]
fn a_required_match_restricts_candidates_to_pairs_that_agree_on_it() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let base_yaml = include_str!("fixtures/test.yaml");
    let required_yaml = base_yaml.replace(
        "comparisons:\n",
        "constraints:\n  required_match: [email]\n\ncomparisons:\n",
    );
    assert_ne!(required_yaml, base_yaml);
    let config = load_config_str(&required_yaml).unwrap();
    let compiled = er_compile::compile(&config).unwrap();
    // The conjunct reached every blocking rule, including its presence half —
    // without that, two records both missing an email would "agree".
    let rules: Vec<String> = match serde_json::from_str::<serde_json::Value>(&compiled.model_json) {
        Ok(v) => v["blocking_rules_to_generate_predictions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["blocking_rule"].as_str().unwrap().to_string())
            .collect(),
        Err(e) => panic!("the compiled model must be JSON: {e}"),
    };
    assert_ne!(rules.len(), 0);
    for rule in &rules {
        assert!(
            rule.contains("l.email = r.email")
                && rule.contains("l.email IS NOT NULL")
                && rule.contains("r.email IS NOT NULL"),
            "every blocking rule must carry the required-match conjunct: {rule}"
        );
    }
}

/// A model compiled from the tenant config must RESOLVE, not merely parse.
///
/// The config's `comparisons:` / `blocking:` blocks were authored, validated at
/// publish, hashed into `config_hash` — and never read by anything that ran.
/// `er-compile` reads them, and its own tests prove the emitted document has the
/// committed model's structure. Structure is not the claim that matters, though:
/// what matters is whether the compiled model finds the same entities.
///
/// So this runs the whole pipeline twice over base_10 — once with the committed
/// EM-trained model, once with the model compiled out of the config that
/// describes it — and compares the partitions. Agreement means the DSL was an
/// accurate description of the matching all along, and that a tenant editing
/// `comparisons:` now gets the behaviour the config claims.
/// The grid search `DEFAULT_FULL_AGREEMENT_BITS` rests on, made reproducible.
///
/// That constant's doc comment records its own derivation and the experiment
/// that confirmed it: "at 20 bits the compiled model finds 18 clusters where
/// there are 10 ... and at 120 bits it finds 9 — it has started *merging
/// distinct people*. 55–60 bits reproduces the committed membership exactly."
///
/// **No committed test reproduced any of it.** The experiment was run once by
/// hand and its result written into prose, so the number every compiled model
/// depends on was protected by nothing: changing it to 120 "to be safe" would
/// have passed every gate while silently merging distinct people — the failure
/// the comment itself calls the more expensive one.
///
/// Now that `compile` reads `thresholds.full_agreement_bits`, the grid is three
/// ordinary resolves. Costs ~1 minute in this tier, which is the right price
/// for the only evidence behind the scale.
#[test]
fn the_score_scale_constant_sits_inside_its_calibrated_region() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    /// Resolve base_10 with the config compiled at `bits`, and return the
    /// entity partition.
    fn resolve_at_scale(tag: &str, bits: f64) -> BTreeSet<BTreeSet<String>> {
        let tmp = std::env::temp_dir().join(format!("er_cli_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("data")).unwrap();
        let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
        let data_path = tmp.join("data").to_string_lossy().into_owned();
        let session = er_cli::open_lake(&catalog, &data_path).unwrap();

        let mut config = load_config_str(include_str!("fixtures/test.yaml")).unwrap();
        config.thresholds.full_agreement_bits = Some(bits);
        let compiled = er_compile::compile(&config).expect("the config compiles at this scale");

        let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
            .lines()
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (a, b) = l.split_once(',').unwrap();
                (a.to_string(), b.to_string())
            })
            .collect();
        let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
            .iter()
            .map(|s| {
                (
                    (*s).to_string(),
                    std::fs::read_to_string(repo_fixture(&format!("base_10/base/{s}.csv")))
                        .unwrap(),
                )
            })
            .collect();
        let tf_csv = repo_fixture("model_test_v1.tf.csv");
        er_cli::run_all(
            &session,
            &config,
            &er_cli::PipelineInputs {
                mode: "full",
                rebuild_reason: None,
                segment: None,
                lexicon: &lexicon,
                ignore_words: &[],
                deliveries: &deliveries,
                model: &er_cli::MatchModel {
                    settings_json: &compiled.model_json,
                    tf_csv_path: std::path::Path::new(&tf_csv),
                    model_version: "v0001",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000001",
                },
                run_id: "01RUNALLFULL0000000000000000",
                ingested_at: "2026-01-01 00:00:00",
                scored_at: "2026-01-02 00:00:00",
                run_at: "2026-01-03 00:00:00",
            },
        )
        .unwrap();
        let partition = partition(&membership_rows(&session));
        drop(session);
        let _ = std::fs::remove_dir_all(&tmp);
        partition
    }

    let golden = membership_golden("base_10", "base");
    let default_bits = er_compile::CompileOptions::default().full_agreement_bits;

    let at_default = resolve_at_scale("scale_default", default_bits);
    let too_quiet = resolve_at_scale("scale_quiet", 20.0);
    let too_loud = resolve_at_scale("scale_loud", 120.0);
    eprintln!(
        "SCALE GRID: truth={} default({default_bits})={} quiet(20)={} loud(120)={}",
        golden.len(),
        at_default.len(),
        too_quiet.len(),
        too_loud.len()
    );

    // The claim that matters: the shipped default resolves the fixture into its
    // committed entities, membership for membership.
    assert_eq!(
        at_default, golden,
        "the default scale must reproduce base_10's committed membership"
    );

    // Too quiet never accumulates enough evidence for the pairs that disagree
    // on a field or two, so it splits entities and finds MORE of them.
    //
    // The exact counts are pinned rather than the direction, because the
    // constant's doc comment states these exact numbers and this test exists to
    // be their gate. A failure here means the calibrating EVIDENCE moved, not
    // that a threshold needs nudging — read the comment on
    // `DEFAULT_FULL_AGREEMENT_BITS` and update it with the new measurement
    // rather than loosening this.
    assert_eq!(
        too_quiet.len(),
        18,
        "the comment claims 20 bits finds 18 clusters where there are {}",
        golden.len()
    );

    // Too loud starts merging distinct records, so it finds FEWER. This is the
    // direction the constant's comment calls the more expensive mistake, and
    // the one a well-meaning "turn it up" would cause.
    assert_eq!(
        too_loud.len(),
        9,
        "the comment claims 120 bits finds 9 clusters where there are {}",
        golden.len()
    );
}

#[test]
fn a_model_compiled_from_the_config_resolves_base_10_like_the_trained_one() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    /// Resolve base_10 with the given settings document and return the partition.
    fn resolve_with(tag: &str, settings_json: &str) -> BTreeSet<BTreeSet<String>> {
        let tmp = std::env::temp_dir().join(format!("er_cli_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("data")).unwrap();
        let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
        let data_path = tmp.join("data").to_string_lossy().into_owned();
        let session = er_cli::open_lake(&catalog, &data_path).unwrap();
        let config = load_config_str(include_str!("fixtures/test.yaml")).unwrap();

        let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
            .lines()
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (a, b) = l.split_once(',').unwrap();
                (a.to_string(), b.to_string())
            })
            .collect();
        let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
            .iter()
            .map(|s| {
                (
                    (*s).to_string(),
                    std::fs::read_to_string(repo_fixture(&format!("base_10/base/{s}.csv")))
                        .unwrap(),
                )
            })
            .collect();
        let tf_csv = repo_fixture("model_test_v1.tf.csv");
        er_cli::run_all(
            &session,
            &config,
            &er_cli::PipelineInputs {
                mode: "full",
                rebuild_reason: None,
                segment: None,
                lexicon: &lexicon,
                ignore_words: &[],
                deliveries: &deliveries,
                model: &er_cli::MatchModel {
                    settings_json,
                    tf_csv_path: std::path::Path::new(&tf_csv),
                    model_version: "v0001",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000001",
                },
                run_id: "01RUNALLFULL0000000000000000",
                ingested_at: "2026-01-01 00:00:00",
                scored_at: "2026-01-02 00:00:00",
                run_at: "2026-01-03 00:00:00",
            },
        )
        .unwrap();
        let partition = partition(&membership_rows(&session));
        drop(session);
        let _ = std::fs::remove_dir_all(&tmp);
        partition
    }

    let config = load_config_str(include_str!("fixtures/test.yaml")).unwrap();
    let compiled = er_compile::compile(&config).expect("the committed config compiles");

    let trained_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let trained = resolve_with("compile_trained", &trained_json);
    let from_config = resolve_with("compile_declared", &compiled.model_json);

    // The committed golden is the reference both must meet.
    let golden = membership_golden("base_10", "base");
    assert_eq!(
        trained, golden,
        "sanity: the trained model must still reproduce base_10's committed membership"
    );
    assert_eq!(
        from_config, golden,
        "a model compiled from the config must resolve base_10 into the same entities as the \
         trained model.\n  compiled: {from_config:#?}\n  golden: {golden:#?}"
    );
}

/// The run ledger's version columns, and the drift guard that reads them.
///
/// Three things were disconnected before this: `write_run_start` hardcoded
/// `mode = "full"` so an incremental run was indistinguishable in the ledger;
/// `lexicon_hash` and `rebuild_reason` were declared columns that nothing ever
/// wrote; and `er_versions::check_mode_preconditions` — the guard that decides
/// whether an incremental run may extend the existing corpus — had zero callers
/// anywhere in the workspace.
#[test]
fn the_run_ledger_records_the_fingerprint_the_drift_guard_reads() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = run_all_base("ledger_fingerprint");

    // The full run wrote its real mode and a lexicon hash.
    let rows: Vec<(String, Option<String>)> = session
        .connection()
        .prepare("select mode, lexicon_hash from lake.main.runs order by started_at desc")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows.len(), 1, "one run so far");
    assert_eq!(rows[0].0, "full");
    let lexicon_hash = rows[0]
        .1
        .clone()
        .expect("the ledger must record the lexicon hash the run scored under");
    assert_ne!(lexicon_hash, "");

    // The run has not been marked succeeded, so there is no prior fingerprint to
    // guard against yet — and a first run is never guarded.
    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let current = er_cli::current_fingerprint(&config, "v0001", &lexicon, &[]);
    assert_eq!(
        current.lexicon_hash.as_deref(),
        Some(lexicon_hash.as_str()),
        "the fingerprint the guard computes must equal the one the ledger stored"
    );

    er_cli::write_run_end(
        &session,
        "01RUNALLFULL0000000000000000",
        "2026-01-04 00:00:00",
    )
    .unwrap();
    let prior = er_cli::prior_fingerprint(&session)
        .unwrap()
        .expect("a succeeded run is a prior fingerprint");
    assert_eq!(prior, current, "nothing drifted between the two reads");

    // An unchanged fingerprint lets an incremental run proceed as incremental.
    let decision = er_versions::check_mode_preconditions(
        Some(&prior),
        &current,
        er_versions::MODE_INCREMENTAL,
        true,
    )
    .unwrap();
    assert_eq!(decision.mode, er_versions::MODE_INCREMENTAL);
    assert!(!decision.escalated(), "no drift -> no promotion");

    // A moved lexicon is drift: the same names no longer mean the same thing, so
    // the corpus cannot be extended incrementally. With escalation allowed, the
    // run is promoted to full instead of refused.
    let mut moved = lexicon.clone();
    moved.push(("zelda".to_string(), "zel".to_string()));
    let drifted = er_cli::current_fingerprint(&config, "v0001", &moved, &[]);
    assert_ne!(drifted.lexicon_hash, prior.lexicon_hash);
    let decision = er_versions::check_mode_preconditions(
        Some(&prior),
        &drifted,
        er_versions::MODE_INCREMENTAL,
        true,
    )
    .unwrap();
    assert!(decision.escalated(), "a moved lexicon must promote the run");
    assert_eq!(decision.mode, er_versions::MODE_FULL);
    assert!(
        decision.drift.iter().any(|d| d.field == "lexicon_hash"),
        "the drift must name the field that moved: {:?}",
        decision.drift
    );

    // Without escalation the same drift is a refusal, which is what the CLI's
    // --mode incremental does for an operator.
    let decision = er_versions::check_mode_preconditions(
        Some(&prior),
        &drifted,
        er_versions::MODE_INCREMENTAL,
        false,
    )
    .unwrap();
    assert!(decision.refused());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn correct_applies_a_staged_assertion_without_rescoring() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = run_all_base("correct");

    // Baseline: 10 entities, and the full run's ledger row.
    let base = membership_rows(&session);
    let base_entities: BTreeSet<String> = base.iter().map(|(e, _)| e.clone()).collect();
    assert_eq!(base_entities.len(), 10);

    // Pick two records sitting in different entities, stage an `always` between
    // them (as the steward drain would), then run `correct` — NO re-ingest/score.
    let mut by_entity: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (e, r) in &base {
        by_entity.entry(e.clone()).or_default().push(r.clone());
    }
    let ents: Vec<(String, Vec<String>)> = by_entity.into_iter().collect();
    let (rec_a, rec_b) = (ents[0].1[0].clone(), ents[1].1[0].clone());
    let action =
        serde_json::json!({ "type": "add_assertion", "kind": "always", "a": rec_a, "b": rec_b });
    er_cli::apply_staged_action(&session, "act-correct", &action, "2026-02-01 00:00:00").unwrap();

    er_cli::run_correct(
        &session,
        &config,
        "01CORRECT0000000000000000AA",
        "2026-02-02 00:00:00",
    )
    .unwrap();

    // The two entities merged (10 -> 9) via reconcile alone.
    let after = membership_rows(&session);
    let entity_of = |rec: &str| after.iter().find(|(_, r)| r == rec).unwrap().0.clone();
    assert_eq!(
        entity_of(&rec_a),
        entity_of(&rec_b),
        "always merged the pair"
    );
    let after_entities: BTreeSet<String> = after.iter().map(|(e, _)| e.clone()).collect();
    assert_eq!(after_entities.len(), 9);

    // The ledger carries both the full run and the correct pass.
    let modes: Vec<String> = session
        .query_strings("select mode from lake.main.runs")
        .unwrap()
        .into_iter()
        .map(|r| r[0].clone())
        .collect();
    assert!(modes.iter().any(|m| m == "full"));
    // `correction_pass`, the value `RUN_MODES` declares — this assertion
    // pinned `correct` for as long as the writer produced it, which is how an
    // undeclared value in an enumerated column stayed invisible.
    assert!(
        modes.iter().any(|m| m == er_versions::MODE_CORRECTION_PASS),
        "correction pass recorded under its declared mode, got {modes:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn train_produces_a_scorable_model() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    // base_10 standardized gives int_std_records to fit on. Training over 23
    // records is degenerate by design (S4.3.2) — this gate proves the training
    // PATH produces artifacts that load + score, not bit-parity params.
    let (session, config, tmp) = standardized_lake("train");

    let template = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let out_model = tmp.join("trained.json");
    let out_tf = tmp.join("trained.tf.csv");
    let report = er_cli::run_train(
        &session,
        &er_cli::TrainInputs {
            template_settings_json: &template,
            deterministic_rules: &[r#"l."email" = r."email""#.to_string()],
            em_rules: &[r#"l."given_name" = r."given_name""#.to_string()],
            recall: 0.9,
            u_max_pairs: 1e7,
            model_version: "vtrain",
            tf_snapshot_id: "01TRAINSNAP0000000000000001",
            // Empty on purpose, and this is the determinism obligation for the
            // label path: with no labels the run must be byte-identical to what
            // it produced before `match_labels` existed. The label pass only
            // ever replaces `m`, so an empty set must not touch anything.
            match_labels: &[],
            entity_type: er_config::EntityType::Person,
        },
        &out_model,
        &out_tf,
    )
    .unwrap();
    assert!(out_model.exists(), "trained settings written");
    assert!(out_tf.exists(), "TF snapshot written");

    // Training now says what it is willing to claim about itself. This was
    // returned by `Linker::train` since EM landed and read by NOTHING —
    // `run_train` discarded the whole outcome — so a session that hit the
    // iteration cap without settling produced a model indistinguishable from
    // one that converged on step two.
    //
    // Asserted as a SHAPE, not as a verdict: whether base_10's one EM rule
    // converges is the engine's business and a golden's, and pinning `true`
    // here would make this test fail for a legitimate change to the EM
    // tolerance. What must hold is that the report describes the sessions that
    // actually ran.
    assert_eq!(report.sessions, 1, "one session per em_rules entry");
    assert!(
        report.max_iterations > 0,
        "a session that ran has iterations"
    );
    assert_eq!(
        report.converged(),
        report.not_converged.is_empty(),
        "the summary and the detail cannot disagree"
    );
    for rule in &report.not_converged {
        assert!(
            !rule.is_empty(),
            "a non-converged session names its blocking rule, or the report is unactionable"
        );
    }

    // The trained artifacts round-trip: a full match with them scores pairs.
    let trained = std::fs::read_to_string(&out_model).unwrap();
    er_cli::run_match(
        &session,
        &load_config_str(include_str!("fixtures/test.yaml")).unwrap(),
        &er_cli::MatchModel {
            settings_json: &trained,
            tf_csv_path: &out_tf,
            model_version: "vtrain",
            tf_snapshot_id: "01TRAINSNAP0000000000000001",
        },
        config.thresholds.review_low,
        "01TRAINRUN00000000000000001",
        "2026-01-02 00:00:00",
    )
    .unwrap();
    let scored = session.count(er_cli::MATCH_SCORES).unwrap();
    assert!(scored >= 1, "the trained model scored at least one pair");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn assertions_enforce_clustering_through_ducklake() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("assert");
    match_model(&session);
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNBASE00000000000000000",
        "2026-01-03 00:00:00",
    )
    .unwrap();

    // Baseline: base_10 resolves to 10 entities.
    let base = membership_rows(&session);
    let base_entities: BTreeSet<String> = base.iter().map(|(e, _)| e.clone()).collect();
    assert_eq!(base_entities.len(), 10, "base_10 baseline is 10 entities");

    // --- `always`: merge two records from two different entities. ---
    let mut by_entity: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (e, r) in &base {
        by_entity.entry(e.clone()).or_default().push(r.clone());
    }
    let ents: Vec<(String, Vec<String>)> = by_entity.into_iter().collect();
    let rec_a = ents[0].1[0].clone();
    let rec_b = ents[1].1[0].clone();
    assert_ne!(
        ents[0].0, ents[1].0,
        "the two records start in different entities"
    );

    let action =
        serde_json::json!({ "type": "add_assertion", "kind": "always", "a": rec_a, "b": rec_b });
    er_cli::apply_staged_action(&session, "act-always", &action, "2026-01-04 00:00:00").unwrap();
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNALW000000000000000000",
        "2026-01-05 00:00:00",
    )
    .unwrap();

    let after = membership_rows(&session);
    let entity_of =
        |rec: &str| -> String { after.iter().find(|(_, r)| r == rec).unwrap().0.clone() };
    assert_eq!(
        entity_of(&rec_a),
        entity_of(&rec_b),
        "the always assertion co-clusters the two records"
    );
    let after_entities: BTreeSet<String> = after.iter().map(|(e, _)| e.clone()).collect();
    assert_eq!(after_entities.len(), 9, "two entities merged into one");

    // --- `never`: split two records that share an entity. ---
    let mut by_entity2: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (e, r) in &after {
        by_entity2.entry(e.clone()).or_default().push(r.clone());
    }
    let (_, members) = by_entity2
        .iter()
        .find(|(_, members)| members.len() >= 2)
        .expect("a multi-member entity to split");
    let (split_a, split_b) = (members[0].clone(), members[1].clone());

    let never =
        serde_json::json!({ "type": "add_assertion", "kind": "never", "a": split_a, "b": split_b });
    er_cli::apply_staged_action(&session, "act-never", &never, "2026-01-06 00:00:00").unwrap();
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNNVR000000000000000000",
        "2026-01-07 00:00:00",
    )
    .unwrap();

    let split = membership_rows(&session);
    let split_entity =
        |rec: &str| -> String { split.iter().find(|(_, r)| r == rec).unwrap().0.clone() };
    assert_ne!(
        split_entity(&split_a),
        split_entity(&split_b),
        "the never assertion separates the two records"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// PR 1.3c through the lake: a protected record is never-cut, and the resulting
/// unsatisfiable `never` surfaces as an open `never_unsatisfiable` review. Three
/// records from distinct entities are chained A=B=C by two `always` edges; the
/// middle (B) is protected and a `never(A, C)` is added. The only A↔C path is the
/// always chain — uncuttable by probability AND blocked by B's protection — so the
/// fixpoint escalates instead of severing anything: A, B, C stay co-clustered and
/// a review is written. (The pure cut-vs-escalate logic is unit-tested in
/// er-reconcile; this exercises `load_protected_keys` + the review surfacing wired
/// through DuckLake.)
#[test]
fn protected_record_is_never_cut_and_escalates_through_ducklake() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("protect");
    match_model(&session);
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNPBASE0000000000000000",
        "2026-01-03 00:00:00",
    )
    .unwrap();

    // One record from each of three distinct entities (deterministic by sort).
    let base = membership_rows(&session);
    let mut by_entity: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (e, r) in &base {
        by_entity.entry(e.clone()).or_default().push(r.clone());
    }
    let mut ents: Vec<(String, Vec<String>)> = by_entity.into_iter().collect();
    ents.sort();
    assert!(ents.len() >= 3, "need three entities to chain");
    for e in &mut ents {
        e.1.sort();
    }
    let (ra, rb, rc) = (
        ents[0].1[0].clone(),
        ents[1].1[0].clone(),
        ents[2].1[0].clone(),
    );
    assert!(ra != rb && rb != rc && ra != rc, "three distinct records");

    // Chain A=B=C with two `always` edges (prob 1.0, model-independent).
    for (i, (x, y)) in [(&ra, &rb), (&rb, &rc)].iter().enumerate() {
        let always =
            serde_json::json!({ "type": "add_assertion", "kind": "always", "a": x, "b": y });
        er_cli::apply_staged_action(
            &session,
            &format!("act-always-{i}"),
            &always,
            "2026-01-04 00:00:00",
        )
        .unwrap();
    }
    // Protect the middle record and forbid the endpoints.
    let protect =
        serde_json::json!({ "type": "protect_record", "record_key": rb, "created_by": "steward" });
    er_cli::apply_staged_action(&session, "act-protect", &protect, "2026-01-04 12:00:00").unwrap();
    let never = serde_json::json!({ "type": "add_assertion", "kind": "never", "a": ra, "b": rc });
    er_cli::apply_staged_action(&session, "act-never", &never, "2026-01-05 00:00:00").unwrap();

    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNPROT00000000000000000",
        "2026-01-06 00:00:00",
    )
    .unwrap();

    // Nothing was cut: A, B, C remain in one entity (B, protected, never severed).
    let after = membership_rows(&session);
    let entity_of = |rec: &str| -> Option<String> {
        after.iter().find(|(_, r)| r == rec).map(|(e, _)| e.clone())
    };
    let ea = entity_of(&ra).expect("A present after reconcile");
    assert_eq!(
        entity_of(&rb),
        Some(ea.clone()),
        "the protected middle record is never cut out"
    );
    assert_eq!(
        entity_of(&rc),
        Some(ea),
        "the endpoint stays co-clustered — the never escalated, nothing was cut"
    );

    // The unsatisfiable never surfaced as an open `never_unsatisfiable` review.
    let (ca, cb) = if ra <= rc {
        (ra.clone(), rc.clone())
    } else {
        (rc.clone(), ra.clone())
    };
    let reviews = session
        .query_strings(
            "select rec_a_key, rec_b_key, status from lake.main.review_queue \
             where reason = 'never_unsatisfiable'",
        )
        .unwrap();
    assert!(
        reviews
            .iter()
            .any(|r| r[0] == ca && r[1] == cb && r[2] == "open"),
        "expected an open never_unsatisfiable review for ({ca}, {cb}), got {reviews:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// E3b's hardest case: a config constraint that contradicts a steward.
///
/// A declared veto becomes a synthetic `never`, and a `never` the fixpoint
/// cannot satisfy must NOT be resolved by guessing. Here C001 and C009 carry
/// different non-blank emails, so an `email` veto forbids them — but a steward
/// has explicitly linked each of them to W001, and `always` edges enter the
/// fixpoint at probability 1.0 while `cut_protect_probability` is 1.0, so
/// `choose_cut_edge` (which needs `value < cut_protect`) can sever neither.
///
/// The designed outcome, and the one asserted here: nothing is cut, the three
/// stay co-clustered, and the unsatisfiable constraint surfaces as an open
/// `never_unsatisfiable` review. A human's explicit merge is not silently
/// reversed by a config rule, and the config rule is not silently dropped
/// either — somebody is told. This is also what the widened escalation gate in
/// `run_reconcile` is for: before E3b it only fired when a protect overlay
/// existed, so a constraint-induced contradiction would have been computed and
/// then thrown away.
#[test]
fn a_veto_a_steward_contradicts_escalates_instead_of_overriding_them() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, base_config, tmp) = standardized_lake("veto_always");
    // Matched under the committed model, which carries no constraint conjuncts —
    // so the direct C001/C009 edge is really in `match_scores` and the synthetic
    // never has something to drop. Reconcile is the only stage given the veto.
    match_model(&session);

    let (a, b, c) = ("crm:C001", "webforms:W001", "crm:C009");
    for (i, (x, y)) in [(a, b), (b, c)].iter().enumerate() {
        let always =
            serde_json::json!({ "type": "add_assertion", "kind": "always", "a": x, "b": y });
        er_cli::apply_staged_action(
            &session,
            &format!("act-veto-always-{i}"),
            &always,
            "2026-01-04 00:00:00",
        )
        .unwrap();
    }

    let vetoed_yaml = include_str!("fixtures/test.yaml").replace(
        "comparisons:\n",
        "constraints:\n  veto: [email]\n\ncomparisons:\n",
    );
    let vetoed_config = load_config_str(&vetoed_yaml).expect("the constrained config loads");
    er_cli::run_reconcile(
        &session,
        &vetoed_config,
        "01RUNVETOALWAYS00000000000",
        "2026-01-06 00:00:00",
    )
    .unwrap();

    let after = membership_rows(&session);
    let entity_of = |rec: &str| -> Option<String> {
        after.iter().find(|(_, r)| r == rec).map(|(e, _)| e.clone())
    };
    let ea = entity_of(a).expect("C001 is present after reconcile");
    assert_eq!(
        entity_of(b),
        Some(ea.clone()),
        "the steward's always edge to W001 must not be cut by a config veto"
    );
    assert_eq!(
        entity_of(c),
        Some(ea),
        "C009 stays co-clustered: the veto escalated rather than severing a human's merge"
    );

    // Tolerate the table's absence rather than unwrapping: with no escalation at
    // all, `review_queue` is never created, and a catalog error is a far less
    // useful failure than "the escalation did not happen".
    let escalations = |session: &Session| -> Vec<(String, String, String)> {
        session
            .query_strings(
                "select rec_a_key, rec_b_key, status from lake.main.review_queue \
                 where reason = 'never_unsatisfiable' order by rec_a_key, rec_b_key",
            )
            .map(|rows| {
                rows.into_iter()
                    .map(|r| (r[0].clone(), r[1].clone(), r[2].clone()))
                    .collect()
            })
            .unwrap_or_default()
    };

    let (ca, cb) = if a <= c { (a, c) } else { (c, a) };
    let reviews = escalations(&session);
    assert!(
        reviews
            .iter()
            .any(|(x, y, status)| x == ca && y == cb && status == "open"),
        "an unsatisfiable CONFIG constraint must reach the review queue just as an \
         unsatisfiable steward never does; expected an open ({ca}, {cb}), got {reviews:?}"
    );

    // And the base path is untouched: the same lake reconciled under the config
    // WITHOUT constraints adds no further escalation, so the widened gate did not
    // start surfacing reviews for every tenant.
    let before = reviews.len();
    er_cli::run_reconcile(
        &session,
        &base_config,
        "01RUNVETOALWAYSBASE0000000",
        "2026-01-07 00:00:00",
    )
    .unwrap();
    assert_eq!(
        escalations(&session).len(),
        before,
        "reconciling without constraints must not add another escalation"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn preview_match_scores_without_committing() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    // Standardized only — run_match is deliberately NOT called, so match_scores
    // does not exist going in. A read-only preview must leave it that way.
    let (session, config, tmp) = standardized_lake("preview");
    let snap_before = session.latest_snapshot_version().unwrap();

    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let preview = er_cli::preview_match(
        &session,
        &config,
        &er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "v0001",
            tf_snapshot_id: "01JWMDTFSNAP00000000000001",
        },
        0.60, // review_low
        0.90, // auto_merge
        200,  // sample_limit
    )
    .unwrap();

    // Same 19 canonical pairs run_match commits at review_low 0.60.
    assert_eq!(preview.total, 19, "preview scores the 19 base_10 pairs");
    assert_eq!(
        preview.would_auto_merge + preview.would_review,
        preview.total,
        "every scored pair buckets into auto-merge or review"
    );
    assert_eq!(preview.sample.len(), 19, "limit 200 returns all 19 pairs");
    assert!(
        preview
            .sample
            .iter()
            .all(|p| !p.evidence.is_empty() && p.evidence != "null"),
        "every sample pair carries an evidence waterfall"
    );
    assert!(
        preview
            .sample
            .windows(2)
            .all(|w| w[0].match_probability >= w[1].match_probability),
        "sample is ordered by descending probability"
    );

    // READ-ONLY: match_scores was never created, and no new lake snapshot was
    // committed — the preview touched nothing durable.
    assert!(
        session
            .count(&format!("(select 1 from {})", er_cli::MATCH_SCORES))
            .is_err(),
        "match_scores must not exist after a read-only preview"
    );
    assert_eq!(
        snap_before,
        session.latest_snapshot_version().unwrap(),
        "preview must not commit a new lake snapshot"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The posterity gate, live half: after the pipeline has run every stage over a
/// real DuckLake catalog, `lake.main` contains ONLY relations the S5 registry
/// declares. The static half (`er-schema`'s `declared_names` test) catches
/// hardcoded names; this catches a dynamically-built one — however a relation
/// gets created, an undeclared survivor in the lake fails here.
#[test]
fn the_lake_contains_only_declared_relations() {
    if !enabled() {
        eprintln!("skipping lake declared-relations gate (set DEDUPE_E2E_DUCKLAKE=1)");
        return;
    }
    let (session, config, tmp) = standardized_lake("declared_only");
    match_model(&session);
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNDECLAREDONLY000000000",
        "2026-01-02 00:00:00",
    )
    .unwrap();
    er_cli::run_golden(&session, &config, "2026-01-03 00:00:00").unwrap();

    let declared: BTreeSet<String> = er_schema::model::all_specs()
        .into_iter()
        .map(|s| s.name)
        .collect();
    let live = session
        .query_strings(
            "select table_name from information_schema.tables \
             where table_catalog = 'lake' and table_schema = 'main'",
        )
        .unwrap();
    let undeclared: Vec<String> = live
        .into_iter()
        .map(|row| row[0].clone())
        .filter(|name| !declared.contains(name))
        .collect();
    assert!(
        undeclared.is_empty(),
        "lake.main relations that no schema authority declares (add the relation \
         to er_schema::model or the entity catalog before creating it): {undeclared:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// Activating a new model version must retire the model it replaces — and the
/// consequence that matters is that a STRICTER model can actually tighten the
/// result.
///
/// Scores are keyed by `(pair, model_version, tf_snapshot_id)`, so a run under a
/// new model writes NEW rows and left the previous model's rows `is_active`.
/// Neither edge read filters by model — `auto_merge_edges_live`, which reconcile
/// clusters from, and `active_page`, which the duplicates surface reads, both
/// take every active row. So two models' verdicts were unioned, silently and for
/// good: 19 pairs became 38 active scores. The sharp end is this test's second
/// half — a model built to be stricter could not change anything, because the
/// looser model it replaced went on merging the records.
#[test]
fn activating_a_new_model_retires_the_one_it_replaces() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("model_retire");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01MODRET00000000000BASE000",
        "2026-01-01 00:00:00",
        "full",
    );
    let loose = active_scores(&session);
    let loose_partition = partition(&membership_rows(&session));
    assert!(!loose.is_empty(), "precondition: the first model scored");

    // A second model identity whose settings are deliberately STRICTER: every
    // comparison level is kept, but the match weights are scaled down so fewer
    // pairs clear `review_low`. Same corpus, same TF snapshot id is NOT reused —
    // identity is (model_version, tf_snapshot_id) and both move.
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let mut settings: serde_json::Value = serde_json::from_str(&model_json).unwrap();
    // Drop the prior hard, which shifts every posterior down.
    settings["probability_two_random_records_match"] = serde_json::json!(1.0e-9);
    let strict_json = settings.to_string();
    // The strict model needs its OWN term-frequency rows. The committed
    // snapshot is keyed by `(model_version, tf_snapshot_id)` and holds only
    // v0001's, so pointing the strict identity at it yields EMPTY frozen TF
    // tables — and `build_frozen_tf_tables` says nothing about that, so this
    // model used to score with every TF adjustment silently dropped. Its
    // strictness then came partly from the missing adjustments rather than only
    // from the lowered prior this test says it is testing. Re-key the same rows
    // onto the new identity so the one declared variable is the only one that
    // moved; `run_match_ensemble` now refuses the empty case outright.
    let strict_tf = tmp.join("model_v0002_strict.tf.csv");
    let base_tf = std::fs::read_to_string(repo_fixture("model_test_v1.tf.csv")).unwrap();
    let mut rekeyed = String::with_capacity(base_tf.len());
    for (i, line) in base_tf.lines().enumerate() {
        if i == 0 || line.is_empty() {
            rekeyed.push_str(line);
        } else {
            let mut cols = line.splitn(3, ',');
            let (_mv, _snap) = (cols.next(), cols.next());
            let rest = cols.next().unwrap_or_default();
            rekeyed.push_str("v0002-strict,01JWMDTFSNAP00000000000002,");
            rekeyed.push_str(rest);
        }
        rekeyed.push('\n');
    }
    std::fs::write(&strict_tf, &rekeyed).unwrap();
    let tf_csv = strict_tf.to_string_lossy().into_owned();

    er_cli::run_match(
        &session,
        &config,
        &er_cli::MatchModel {
            settings_json: &strict_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "v0002-strict",
            tf_snapshot_id: "01JWMDTFSNAP00000000000002",
        },
        config.thresholds.review_low,
        "01MODRET0000000000STRICT00",
        "2026-02-01 00:00:00",
    )
    .unwrap();

    // Exactly one model identity may be active.
    let by_model = session
        .query_strings(&format!(
            "select model_version, cast(count(*) as varchar)
             from {} where is_active group by model_version order by model_version",
            er_cli::MATCH_SCORES
        ))
        .unwrap();
    assert_eq!(
        by_model.len(),
        1,
        "only the live model's scores may be active, found {by_model:?}"
    );
    assert_eq!(by_model[0][0], "v0002-strict");

    // The retired rows are still THERE — retiring is not deleting, so the
    // previous model's verdicts stay auditable and a review can still cite them.
    let retired = session
        .query_strings(&format!(
            "select cast(count(*) as varchar) from {} \
             where not is_active and model_version = 'v0001'",
            er_cli::MATCH_SCORES
        ))
        .unwrap();
    assert_eq!(
        retired[0][0],
        loose.len().to_string(),
        "every one of the old model's scores should be retired, not dropped"
    );
    let stamped = session
        .query_strings(&format!(
            "select cast(count(*) as varchar) from {} \
             where not is_active and invalidated_run_id = '01MODRET0000000000STRICT00' \
               and invalidated_at is not null",
            er_cli::MATCH_SCORES
        ))
        .unwrap();
    assert_eq!(
        stamped[0][0],
        loose.len().to_string(),
        "retirement must record which run did it and when"
    );

    // And the point of all of it: the stricter model now decides the clustering.
    let strict = active_scores(&session);
    assert!(
        strict.len() < loose.len(),
        "precondition: the second model must really be stricter ({} vs {} pairs)",
        strict.len(),
        loose.len()
    );
    er_cli::run_reconcile(
        &session,
        &config,
        "01MODRET000000000000RECON0",
        "2026-02-01 00:00:00",
    )
    .unwrap();
    let strict_partition = partition(&membership_rows(&session));
    assert!(
        strict_partition.len() > loose_partition.len(),
        "a stricter model must split entities the looser one merged; \
         {} entities before, {} after",
        loose_partition.len(),
        strict_partition.len()
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The labelling queue must offer the pairs the model is UNSURE about.
///
/// This is uncertainty sampling, and it is the difference between a labelling
/// session that teaches the model something and one that wastes a human's
/// attention. A queue ordered by score descending offers the pairs it is
/// already most confident about — which confirm what it knows and move its m/u
/// estimates almost not at all. The pairs either side of the decision threshold
/// are where it is actually wrong.
///
/// Asserted here rather than in the Postgres tier because it needs real scores
/// to order: the ordering is a property of `match_scores`, and a test over an
/// empty or synthetic table could not tell the two orderings apart.
#[test]
fn the_labeling_queue_offers_the_least_certain_pairs_first() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = run_all_base("labeling_queue");
    let threshold = config.thresholds.auto_merge;

    let page = er_entities::match_score::read::uncertain_page(
        session.connection(),
        session.latest_snapshot_version().unwrap(),
        threshold,
        config.thresholds.review_low,
        1.0,
        50,
    )
    .unwrap();
    assert!(
        page.len() >= 5,
        "base_10 should offer several scored pairs to label, got {}",
        page.len()
    );

    // Non-decreasing distance from the threshold — the ordering claim itself.
    let distance = |p: f64| (p - threshold).abs();
    let mut previous = f64::NEG_INFINITY;
    for row in &page {
        let d = distance(row.match_probability);
        assert!(
            d >= previous - 1e-12,
            "pairs must arrive least-certain first, but the distance from the \
             threshold went {previous} then {d}"
        );
        previous = d;
    }

    // And the ordering is not accidentally the same as by-probability, or the
    // assertion above would hold for a queue that does the useless thing.
    let by_probability: Vec<String> = {
        let mut rows: Vec<_> = page.iter().collect();
        rows.sort_by(|a, b| b.match_probability.total_cmp(&a.match_probability));
        rows.iter()
            .map(|r| format!("{}|{}", r.rec_a_key, r.rec_b_key))
            .collect()
    };
    let as_served: Vec<String> = page
        .iter()
        .map(|r| format!("{}|{}", r.rec_a_key, r.rec_b_key))
        .collect();
    assert_ne!(
        as_served, by_probability,
        "the uncertainty order must differ from score order on this corpus, or \
         this test cannot distinguish the two"
    );

    // The first pair offered really is the closest to the threshold in the
    // whole active set, not merely first in whatever order came back.
    let closest = page
        .iter()
        .map(|r| distance(r.match_probability))
        .fold(f64::INFINITY, f64::min);
    assert!(
        (distance(page[0].match_probability) - closest).abs() < 1e-12,
        "the first pair offered is not the least certain one"
    );

    // Deterministic: the same request returns the same page, so a labeller who
    // reloads does not get a reshuffled list.
    let again = er_entities::match_score::read::uncertain_page(
        session.connection(),
        session.latest_snapshot_version().unwrap(),
        threshold,
        config.thresholds.review_low,
        1.0,
        50,
    )
    .unwrap();
    assert_eq!(
        again
            .iter()
            .map(|r| format!("{}|{}", r.rec_a_key, r.rec_b_key))
            .collect::<Vec<_>>(),
        as_served,
        "the queue must be deterministic across identical requests"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A run must leave its metrics behind, and they must agree with the corpus.
///
/// Every dashboard number has always been computed live from the lake, so the
/// product could say what is true now and nothing about the direction of
/// travel — and "is the duplicate rate going up" is the question an operator
/// actually has. Nothing was retained to answer it.
///
/// The counts are checked against the lake they describe rather than against
/// constants, so the test says "the snapshot is true" instead of "the snapshot
/// is what it was when I wrote this".
#[test]
fn a_run_records_metrics_that_agree_with_the_corpus() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = run_all_base("metrics");

    let snapshots = er_entities::metric_snapshot::read::recent(
        session.connection(),
        session.latest_snapshot_version().unwrap(),
        10,
    )
    .unwrap();
    assert_eq!(
        snapshots.len(),
        1,
        "a run should leave exactly one snapshot, got {}",
        snapshots.len()
    );
    let snap = &snapshots[0];
    assert_eq!(snap.run_id, "01RUNALLFULL0000000000000000");

    // Against the corpus it describes, not against constants.
    let one = |sql: &str| -> i64 {
        session.query_strings(sql).unwrap()[0][0]
            .parse()
            .unwrap_or(-1)
    };
    let records = one(&format!("select count(*) from {}", er_cli::INT_STD_RECORDS));
    let partition = partition(&membership_rows(&session));
    let entities = i64::try_from(partition.len()).unwrap();
    let dup_groups = i64::try_from(partition.iter().filter(|c| c.len() > 1).count()).unwrap();
    let dup_records: i64 = partition
        .iter()
        .filter(|c| c.len() > 1)
        .map(|c| i64::try_from(c.len()).unwrap())
        .sum();
    let largest = partition
        .iter()
        .map(|c| i64::try_from(c.len()).unwrap())
        .max()
        .unwrap_or(0);

    assert_eq!(snap.records, records, "records");
    assert_eq!(snap.entities, entities, "entities");
    assert_eq!(snap.duplicate_groups, dup_groups, "duplicate groups");
    assert_eq!(
        snap.duplicate_records, dup_records,
        "duplicate RECORDS, not groups — counting groups calls a five-record \
         cluster and a two-record cluster the same amount of duplication"
    );
    assert_eq!(snap.largest_group, largest, "largest group");
    assert!(
        snap.duplicate_records > snap.duplicate_groups,
        "base_10 has clusters bigger than two, so these must differ — if they \
         are equal the test cannot tell the two definitions apart"
    );

    // The threshold bands, against the scores they summarise.
    let auto = one(&format!(
        "select count(*) from {} where is_active and match_probability >= {}",
        er_cli::MATCH_SCORES,
        config.thresholds.auto_merge
    ));
    assert_eq!(snap.auto_merge_pairs, auto, "auto-merge pairs");
    assert!(
        snap.auto_merge_pairs > 0,
        "base_10 should have merged something"
    );

    // Re-running the same id CORRECTS the snapshot instead of adding a second —
    // a correction pass and a retry both reuse a run id.
    er_cli::write_metric_snapshot(
        &session,
        &config,
        "01RUNALLFULL0000000000000000",
        "2026-02-01 00:00:00",
    )
    .unwrap();
    let after = er_entities::metric_snapshot::read::recent(
        session.connection(),
        session.latest_snapshot_version().unwrap(),
        10,
    )
    .unwrap();
    assert_eq!(after.len(), 1, "re-running a run id must not double-count");
    assert!(
        after[0].captured_at.to_string().starts_with("2026-02-01"),
        "the correction should have moved the captured_at, got {}",
        after[0].captured_at
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// Per-record quality scoring, and the judgement that makes it mean something.
///
/// The easy version of this feature scores a missing email as both incomplete
/// AND invalid, which penalises one absence twice and makes "fill in the
/// blanks" look like it improves validity. So the assertions below are mostly
/// about the dimensions being INDEPENDENT: a record missing a field must lose
/// completeness without losing validity, and a record whose source publishes no
/// timestamp must not be dragged to the bottom of the work queue for it.
#[test]
fn record_quality_scores_each_dimension_only_where_it_applies() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, base_config, tmp) = run_all_base("quality");

    // Unconfigured writes nothing at all — the table's absence is the no-op.
    assert!(
        !er_cli::write_record_quality(
            &session,
            &base_config,
            "01QUALITY0000000000000000000",
            "2026-01-03 00:00:00"
        )
        .unwrap(),
        "an unset data_quality block must score nothing"
    );

    let config = with_data_quality(&base_config);
    assert!(
        er_cli::write_record_quality(
            &session,
            &config,
            "01QUALITY0000000000000000000",
            "2026-01-03 00:00:00"
        )
        .unwrap(),
        "a configured block must score"
    );

    let rows = er_entities::record_quality::read::worst(
        session.connection(),
        session.latest_snapshot_version().unwrap(),
        100.0,
        500,
    )
    .unwrap();
    let records: i64 = session
        .query_strings(&format!("select count(*) from {}", er_cli::INT_STD_RECORDS))
        .unwrap()[0][0]
        .parse()
        .unwrap();
    assert_eq!(
        i64::try_from(rows.len()).unwrap(),
        records,
        "every record in the corpus should be scored"
    );

    for r in &rows {
        assert!(
            r.score.is_finite() && (0.0..=100.0).contains(&r.score),
            "{} scored {}",
            r.record_key,
            r.score
        );
        assert!((0.0..=1.0).contains(&r.completeness));
        if let Some(v) = r.validity {
            assert!((0.0..=1.0).contains(&v), "validity {v}");
        }
        if let Some(f) = r.freshness {
            assert!((0.0..=1.0).contains(&f), "freshness {f}");
        }
    }

    // The scores must DISCRIMINATE. base_10 deliberately contains records with
    // missing emails and missing phones, so a scorer that works will spread
    // them out; one that returns a constant would pass every assertion above.
    let min = rows.iter().map(|r| r.score).fold(f64::INFINITY, f64::min);
    let max = rows
        .iter()
        .map(|r| r.score)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        max - min > 1.0,
        "the scores must distinguish records (min {min}, max {max}) — a constant \
         score would satisfy every range check above"
    );

    // The judgement: a record MISSING its email loses completeness and is NOT
    // marked invalid for it. base_10's crm:C008 has no email address.
    let incomplete = rows
        .iter()
        .find(|r| r.record_key == "crm:C008")
        .expect("crm:C008 is in base_10");
    let complete = rows
        .iter()
        .find(|r| r.record_key == "crm:C001")
        .expect("crm:C001 is in base_10");
    assert!(
        incomplete.completeness < complete.completeness,
        "a record with no email must be less complete ({} vs {})",
        incomplete.completeness,
        complete.completeness
    );
    assert_eq!(
        incomplete.validity.map(|v| v >= 1.0),
        Some(true),
        "a missing email must not count as an INVALID email — that penalises \
         one absence twice; crm:C008's remaining validatable fields are fine, \
         so its validity is 1.0, got {:?}",
        incomplete.validity
    );

    // Re-scoring corrects rather than duplicating.
    er_cli::write_record_quality(&session, &config, "01QUALITY2", "2026-06-01 00:00:00").unwrap();
    let again = er_entities::record_quality::read::worst(
        session.connection(),
        session.latest_snapshot_version().unwrap(),
        100.0,
        500,
    )
    .unwrap();
    assert_eq!(
        again.len(),
        rows.len(),
        "re-scoring must not duplicate rows"
    );
    // Five months later, the same records are staler, so scores must have moved
    // DOWN — freshness is actually being computed rather than stubbed.
    let before: f64 = rows.iter().map(|r| r.score).sum();
    let after: f64 = again.iter().map(|r| r.score).sum();
    assert!(
        after < before,
        "scoring the same corpus five months later must lower freshness \
         (total {after} vs {before})"
    );

    // The distribution read reports buckets, not just a mean — a mean of 70 can
    // be every record at 70 or half at 95 and half at 45.
    let dist = er_entities::record_quality::read::distribution(
        session.connection(),
        session.latest_snapshot_version().unwrap(),
    )
    .unwrap();
    let d = &dist[0];
    assert_eq!(d.scored, Some(i64::try_from(rows.len()).unwrap()));
    let bucketed =
        d.below_50.unwrap_or(0) + d.between_50_80.unwrap_or(0) + d.at_least_80.unwrap_or(0);
    assert_eq!(
        bucketed,
        i64::try_from(again.len()).unwrap(),
        "every scored record must land in exactly one bucket"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A `data_quality` config, added in code so the committed fixture's
/// `config_hash` and the config golden stay untouched.
fn with_data_quality(config: &Config) -> Config {
    let mut c = config.clone();
    c.data_quality = er_config::DataQuality {
        completeness: [
            ("given_name".to_string(), 1.0),
            ("family_name".to_string(), 1.0),
            ("email".to_string(), 2.0),
            ("phone_e164".to_string(), 1.0),
            ("birth_date".to_string(), 1.0),
        ]
        .into_iter()
        .collect(),
        weights: er_config::DataQualityWeights {
            completeness: 1.0,
            validity: 1.0,
            freshness: 1.0,
        },
        fresh_days: 90,
        stale_days: 1095,
    };
    c
}

/// #1615 acceptance: the transform preview equals what a run standardizes for
/// the same rows. A draft carrying rules on four attributes is previewed for
/// every source over all of each column's distinct values; the stage then runs
/// under the same draft, and each previewed value's standardized columns must
/// equal the stored row of the record the preview computed them from. A small
/// sample returns no more than it was asked for.
#[test]
fn the_transform_preview_is_what_a_run_standardizes() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    use er_config::TransformRule;

    let (session, config, tmp) = standardized_lake("transform_preview");
    let mut draft = config.clone();
    draft.transforms = [
        (
            "given_name".to_string(),
            vec![
                TransformRule::Trim,
                TransformRule::Dictionary {
                    map: [("Bob".to_string(), "Robert".to_string())]
                        .into_iter()
                        .collect(),
                },
            ],
        ),
        (
            "phone".to_string(),
            vec![TransformRule::Strip {
                chars: "()- ".to_string(),
            }],
        ),
        ("email".to_string(), vec![TransformRule::Upper]),
        (
            "address_line".to_string(),
            vec![TransformRule::RegexReplace {
                pattern: " Street\\b".to_string(),
                replacement: " St".to_string(),
            }],
        ),
    ]
    .into_iter()
    .collect();

    let snapshot = session.latest_snapshot_version().unwrap();
    let mut previews = Vec::new();
    for source in ["crm", "billing", "webforms"] {
        for attribute in ["given_name", "phone", "email", "address_line", "addr_city"] {
            let preview = er_cli::transform_preview::preview_transforms(
                &session,
                snapshot,
                &draft,
                &er_cli::transform_preview::PreviewRequest {
                    source,
                    attribute,
                    sample: 100,
                    lexicon: &lexicon_pairs(),
                    ignore_words: &[],
                },
            )
            .unwrap();
            assert!(preview.records > 0, "{source}.{attribute} has live records");
            assert_eq!(
                i64::try_from(preview.values.len()).unwrap(),
                preview.distinct_values,
                "a sample of 100 covers every distinct value of base_10"
            );
            for value in &preview.values {
                let rules = draft.transforms.get(attribute).map_or(0, Vec::len);
                assert_eq!(value.steps.len(), rules, "one output per rule");
                if rules > 0 {
                    assert_eq!(value.final_value, value.steps.last().cloned().flatten());
                } else {
                    assert_eq!(value.final_value, value.raw, "no rule, no change");
                }
            }
            previews.push((source, attribute, preview));
        }
    }
    // The dictionary step is visible as a step, not only in the result.
    let bob = previews
        .iter()
        .flat_map(|(_, attribute, p)| p.values.iter().map(move |v| (*attribute, v)))
        .find(|(attribute, v)| *attribute == "given_name" && v.raw.as_deref() == Some("Bob"))
        .map(|(_, v)| v.clone())
        .expect("base_10 delivers a Bob");
    assert_eq!(bob.steps[0].as_deref(), Some("Bob"));
    assert_eq!(bob.steps[1].as_deref(), Some("Robert"));

    // The stage, under the same draft.
    er_cli::run_standardize(&session, &draft, "2026-01-01 00:00:00").unwrap();
    for (source, attribute, preview) in &previews {
        for value in &preview.values {
            for (column, previewed) in &value.standardized {
                let stored = session
                    .query_strings(&format!(
                        "select cast({column} as varchar) from {std} where record_key = '{source}:{id}'",
                        std = er_cli::INT_STD_RECORDS,
                        id = value.example_record_id,
                    ))
                    .unwrap();
                let stored = stored
                    .first()
                    .and_then(|r| r.first())
                    .filter(|v| v.as_str() != "NULL")
                    .cloned();
                assert_eq!(
                    previewed, &stored,
                    "{source}.{attribute} {:?} -> {column}: the preview is the stage",
                    value.raw
                );
            }
        }
    }

    // The sample is a ceiling.
    let small = er_cli::transform_preview::preview_transforms(
        &session,
        snapshot,
        &draft,
        &er_cli::transform_preview::PreviewRequest {
            source: "crm",
            attribute: "email",
            sample: 2,
            lexicon: &lexicon_pairs(),
            ignore_words: &[],
        },
    )
    .unwrap();
    assert_eq!(
        small.values.len(),
        2,
        "never more than the requested sample"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Cleanse rules must change the standardized corpus — and the absence of them
/// must change nothing at all.
///
/// Both halves matter. The second is the determinism contract: every
/// `std_hashes` golden in the repo was produced without a `transforms` block,
/// so a config with none must produce byte-identical staging SQL. The first is
/// the feature: a rule that compiles and has no effect is the failure mode a
/// config DSL falls into (this repo has already had one — the `comparisons`
/// levels nothing compiled, #216).
#[test]
fn cleanse_rules_change_the_corpus_and_their_absence_changes_nothing() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    use er_config::TransformRule;

    let (session, config, tmp) = standardized_lake("transform_none");
    let baseline: Vec<Vec<String>> = session
        .query_strings(&format!(
            "select record_key, coalesce(given_name,''), coalesce(email,'') \
             from {} order by record_key",
            er_cli::INT_STD_RECORDS
        ))
        .unwrap();
    assert!(!baseline.is_empty(), "the base corpus standardized");

    // Two rules, chosen to show the interaction with the normalizers rather
    // than hide it.
    //
    // A CASE rule on `given_name` is invisible in the stored value, because
    // cleanse runs BEFORE `name_norm` and `name_norm` lowercases. That is not a
    // bug and it is worth asserting: an operator reaching for "upper-case the
    // names" will get no visible change, and the reason is the ordering the
    // feature is built on.
    let mut cased = config.clone();
    cased.transforms = [(
        "given_name".to_string(),
        vec![TransformRule::Upper, TransformRule::Trim],
    )]
    .into_iter()
    .collect();
    er_cli::run_standardize(&session, &cased, "2026-01-01 00:00:00").unwrap();
    let after_case: Vec<Vec<String>> = session
        .query_strings(&format!(
            "select record_key, coalesce(given_name,''), coalesce(email,'') \
             from {} order by record_key",
            er_cli::INT_STD_RECORDS
        ))
        .unwrap();
    assert_eq!(
        after_case, baseline,
        "a case rule on a field the normalizer lowercases has no visible effect \
         — cleanse runs BEFORE standardization, and name_norm has the last word"
    );

    // A rule that changes the CHARACTERS does survive. base_10's
    // `webforms:W001` is "Bob"; the lexicon already treats Bob and Robert as
    // variants, so correcting it at source is a real cleanse operation.
    let mut ruled = config.clone();
    ruled.transforms = [(
        "given_name".to_string(),
        vec![TransformRule::Dictionary {
            map: [("Bob".to_string(), "Robert".to_string())]
                .into_iter()
                .collect(),
        }],
    )]
    .into_iter()
    .collect();
    er_cli::run_standardize(&session, &ruled, "2026-01-01 00:00:00").unwrap();
    let after: Vec<Vec<String>> = session
        .query_strings(&format!(
            "select record_key, coalesce(given_name,''), coalesce(email,'') \
             from {} order by record_key",
            er_cli::INT_STD_RECORDS
        ))
        .unwrap();
    assert_eq!(after.len(), baseline.len(), "same records");
    assert_ne!(
        after, baseline,
        "a dictionary rule must change the corpus — a rule that compiles and \
         does nothing is exactly the trap the uncompiled comparisons DSL fell \
         into"
    );

    // Specifically the targeted record and column, and only those.
    let changed: Vec<&Vec<String>> = after
        .iter()
        .zip(&baseline)
        .filter(|(a, b)| a[1] != b[1])
        .map(|(a, _)| a)
        .collect();
    assert_eq!(
        changed.len(),
        1,
        "exactly the one record whose given name was Bob: {changed:?}"
    );
    assert_eq!(changed[0][0], "webforms:W001");
    assert_eq!(
        changed[0][1], "robert",
        "the rule rewrote the raw value and the normalizer then lowercased it, \
         which is the ordering this feature is built on"
    );
    let changed_emails = after
        .iter()
        .zip(&baseline)
        .filter(|(a, b)| a[2] != b[2])
        .count();
    assert_eq!(
        changed_emails, 0,
        "a rule on given_name must not touch email"
    );

    // Re-standardizing with NO rules restores the baseline exactly — the
    // determinism contract every std_hashes golden depends on.
    er_cli::run_standardize(&session, &config, "2026-01-01 00:00:00").unwrap();
    let restored: Vec<Vec<String>> = session
        .query_strings(&format!(
            "select record_key, coalesce(given_name,''), coalesce(email,'') \
             from {} order by record_key",
            er_cli::INT_STD_RECORDS
        ))
        .unwrap();
    assert_eq!(
        restored, baseline,
        "a config with no transforms must standardize byte-identically"
    );

    // The preview shows only rows the rules CHANGE, against the RAW values —
    // previewing against standardized values would answer the wrong question.
    let preview =
        er_cli::preview_transform(&session, &config, "given_name", &[TransformRule::Upper], 5)
            .unwrap();
    assert!(
        !preview.is_empty(),
        "upper-casing mixed-case names should preview some changes"
    );
    for (key, before, after_val) in &preview {
        assert_ne!(
            before, after_val,
            "{key}: the preview must only list rows the rule changes"
        );
        assert_eq!(after_val, &before.to_uppercase());
    }

    // A dictionary passes unmatched values THROUGH rather than nulling them —
    // it is a correction list, not an allowlist, and the other behaviour would
    // silently delete most of a column.
    let dict = er_cli::preview_transform(
        &session,
        &config,
        "given_name",
        &[TransformRule::Dictionary {
            map: [("Bob".to_string(), "Robert".to_string())]
                .into_iter()
                .collect(),
        }],
        50,
    )
    .unwrap();
    for (key, before, after_val) in &dict {
        assert_eq!(
            (before.as_str(), after_val.as_str()),
            ("Bob", "Robert"),
            "{key}: only the mapped value should change"
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn named_street_dictionary_changes_standardization_and_preview() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("named_streets");
    let read = || {
        session.query_strings(&format!(
        "select record_key, coalesce(addr_street, ''), coalesce(email, '') from {} order by record_key",
        er_cli::INT_STD_RECORDS
    )).unwrap()
    };
    let baseline = read();
    let mut changed = config.clone();
    changed.replacement_dictionaries.insert(
        "street_types".into(),
        ["Street", "St", "St.", "Road", "Rd", "Rd."]
            .into_iter()
            .map(|word| (word.to_string(), "Boulevard".to_string()))
            .collect(),
    );
    let rule = er_config::TransformRule::NamedDictionary {
        dictionary: "street_types".into(),
        mode: er_config::DictionaryMode::Words,
    };
    changed
        .transforms
        .insert("address_line".into(), vec![rule.clone()]);
    let preview =
        er_cli::preview_transform(&session, &changed, "address_line", &[rule], 50).unwrap();
    assert!(
        !preview.is_empty(),
        "the named street list must be visible in preview"
    );
    assert!(
        preview
            .iter()
            .all(|(_, before, after)| before != after && after.contains("Boulevard"))
    );
    er_cli::run_standardize(&session, &changed, "2026-01-01 00:00:00").unwrap();
    let after = read();
    assert_eq!(after.len(), baseline.len());
    assert_ne!(
        after, baseline,
        "the named list must change stored standardized addresses"
    );
    assert!(
        after
            .iter()
            .zip(&baseline)
            .all(|(a, b)| a[0] == b[0] && a[2] == b[2]),
        "other attributes and record identities are unchanged"
    );
    er_cli::run_standardize(&session, &config, "2026-01-01 00:00:00").unwrap();
    assert_eq!(
        read(),
        baseline,
        "removing the named list restores the original corpus"
    );
    let _ = std::fs::remove_dir_all(tmp);
}

/// E5b: a ONE-member ensemble must be indistinguishable from the single-model
/// path — same active scores, bit for bit, and the same partition.
///
/// This is the obligation E7 and E6b each discharged in their own terms, and it
/// is why `run_all` delegates to `run_all_ensemble` with a one-member slice
/// instead of keeping a second code path: the only way a "both paths agree"
/// claim can rot is if there are two paths.
#[test]
fn a_one_member_ensemble_is_the_single_model_path() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let member = || er_cli::EnsembleMember {
        model: er_cli::MatchModel {
            settings_json: &model_json,
            tf_csv_path: std::path::Path::new(&tf_csv),
            model_version: "v0001",
            tf_snapshot_id: "01JWMDTFSNAP00000000000001",
        },
        name: "default",
    };

    // The single-model path, unchanged.
    let (plain_session, config, plain_tmp) = open_seeded_lake("inveq_plain");
    run_all_phase(
        &plain_session,
        &config,
        "incremental_batch",
        "base",
        "01INVEQ000000000000PLAIN00",
        "2026-01-01 00:00:00",
        "full",
    );
    let plain_scores = active_scores(&plain_session);
    let plain_partition = partition(&membership_rows(&plain_session));
    let plain_identity = run_identity(&plain_session);
    drop(plain_session);

    // The same corpus, scored through the ensemble entry point with one member.
    let (ens_session, _, ens_tmp) = open_seeded_lake("inveq_ensemble");
    let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
        .iter()
        .filter_map(|s| {
            std::fs::read_to_string(repo_fixture(&format!("incremental_batch/base/{s}.csv")))
                .ok()
                .map(|csv| ((*s).to_string(), csv))
        })
        .collect();
    er_cli::run_all_ensemble(
        &ens_session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon_pairs(),
            ignore_words: &[],
            deliveries: &deliveries,
            model: &member().model,
            run_id: "01INVEQ000000000000PLAIN00",
            ingested_at: "2026-01-01 00:00:00",
            scored_at: "2026-01-01 00:00:00",
            run_at: "2026-01-01 00:00:00",
        },
        &[member()],
    )
    .unwrap();

    assert_eq!(
        active_scores(&ens_session),
        plain_scores,
        "a one-member ensemble must score bit-identically"
    );
    assert_eq!(
        partition(&membership_rows(&ens_session)),
        plain_partition,
        "...and cluster identically"
    );
    // And the run ledger must record the BARE model_version, not `default=v0001`
    // — otherwise every existing tenant's next incremental run would see a
    // fingerprint drift and be promoted to a full rebuild it does not need.
    assert_eq!(
        run_identity(&ens_session),
        plain_identity,
        "a one-member ensemble records the bare identity"
    );
    assert_eq!(
        run_identity(&ens_session),
        vec![(
            "v0001".to_string(),
            "01JWMDTFSNAP00000000000001".to_string()
        )]
    );
    drop(ens_session);
    let _ = std::fs::remove_dir_all(&plain_tmp);
    let _ = std::fs::remove_dir_all(&ens_tmp);
}

/// E5b: two members both score the corpus, both identities stay ACTIVE, and the
/// edge set is their union.
///
/// The load-bearing assertion is that BOTH identities are active. E5a's
/// `retire_other_models` takes the live set as a list precisely so an ensemble
/// can pass all of it at once; calling it per member — the obvious way to write
/// the loop — would have each member retire the ones scored before it, which is
/// E5a's original bug reappearing inside the ensemble. That failure mode is
/// invisible in a score count and obvious here.
/// Adding a member to a live ensemble must not retire the existing member.
///
/// The scenario is ordinary — a tenant adds a second model to `models:` — and
/// it is the one that exposes the retirement hazard, because the NEW member has
/// no ledger and falls back to a full pass while its sibling reuses.
///
/// A full fallback used to route through `run_match`, which is a one-member
/// `run_match_ensemble` whose retirement sweep takes only that member's
/// identity. So a member falling back to full retired every OTHER member of the
/// same ensemble. Harmless when it happened first (the later members rescore
/// anyway) and silent corruption when it happened last: the members already
/// scored in that run were retired and never revisited. The fallback now
/// retires once with the whole live set and then scores the one member.
#[test]
fn adding_a_member_does_not_retire_the_one_already_scored() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("ens_add_member");

    // One member, scored whole.
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01ENSADD0000000000000BASE0",
        "2026-01-01 00:00:00",
        "full",
    );
    let loose_before = active_scores_by_model(&session)
        .into_keys()
        .filter(|(_, _, m)| m == "v0001")
        .count();
    assert!(loose_before > 0, "precondition: the first member scored");

    // Now a second member joins. It is LAST in the list on purpose: that is the
    // position where the old behaviour corrupted rather than merely churned.
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let mut strict: serde_json::Value = serde_json::from_str(&model_json).unwrap();
    strict["probability_two_random_records_match"] = serde_json::json!(1.0e-9);
    let strict_json = strict.to_string();
    let strict_tf = tmp.join("strict.tf.csv");
    rekey_tf(
        &tf_csv,
        &strict_tf,
        "v0002-strict",
        "01JWMDTFSNAP00000000000002",
    );
    let members = [
        er_cli::EnsembleMember {
            model: er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            name: "loose",
        },
        er_cli::EnsembleMember {
            model: er_cli::MatchModel {
                settings_json: &strict_json,
                tf_csv_path: &strict_tf,
                model_version: "v0002-strict",
                tf_snapshot_id: "01JWMDTFSNAP00000000000002",
            },
            name: "strict",
        },
    ];
    let deltas = er_cli::run_match_ensemble_incremental(
        &session,
        &config,
        &members,
        config.thresholds.review_low,
        "01ENSADD00000000000000ADD0",
        "2026-06-01 00:00:00",
        None,
    )
    .unwrap();

    // The established member reuses; the new one has no ledger and says so.
    assert_eq!(
        deltas[0].mode,
        er_versions::MODE_INCREMENTAL,
        "the established member had a ledger and should have reused it ({:?})",
        deltas[0].full_reason
    );
    assert_eq!(
        deltas[1].mode,
        er_versions::MODE_FULL,
        "a member with no ledger must score the whole corpus"
    );

    let after = active_scores_by_model(&session);
    let loose_after = after.keys().filter(|(_, _, m)| m == "v0001").count();
    let strict_after = after.keys().filter(|(_, _, m)| m == "v0002-strict").count();
    assert_eq!(
        loose_after, loose_before,
        "adding a member retired the existing member's scores: {loose_before} -> {loose_after}"
    );
    assert!(
        strict_after > 0,
        "the new member scored nothing, so this test is not exercising a \
         two-member ensemble"
    );

    // And the ledger holds both, which is what lets the NEXT pass be
    // incremental for both.
    assert_eq!(
        ledger_identities(&session)
            .iter()
            .map(|(m, _)| m.as_str())
            .collect::<Vec<_>>(),
        vec!["v0001", "v0002-strict"],
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A per-member threshold changes which edges cluster, and the correction pass
/// uses the thresholds the SCORING run applied (E5b-2c).
///
/// `auto_merge_edges_live` compares every active row against one number, which
/// is correct for one model and silently wrong for several: a strict model
/// built for precision and a loose one built for recall cannot share a
/// threshold without one of them being wrong.
///
/// The second half is the reason the resolved ensemble lives on the RUN ROW
/// rather than being looked up from the config. A correction pass re-clusters
/// scores a PREVIOUS run produced, and it has only the lake in scope — so the
/// thresholds have to travel with the run that applied them, or the pass
/// re-clusters yesterday's scores under a number that was never applied to
/// them.
#[test]
fn a_per_member_threshold_decides_which_edges_cluster() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("per_member_threshold");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01PERMEMBER000000000BASE00",
        "2026-01-01 00:00:00",
        "full",
    );
    let baseline = partition(&membership_rows(&session));
    let scored: i64 = session
        .query_strings(&format!(
            "select count(*) from {} where is_active",
            er_cli::MATCH_SCORES
        ))
        .unwrap()[0][0]
        .parse()
        .unwrap();
    assert!(scored > 0, "precondition: the run scored something");

    // Re-cluster the SAME scores under a member threshold of 1.1 — above every
    // possible probability, so no edge can clear it. Every record must become
    // its own entity. This is the assertion that fails if reconcile ignores the
    // run row and falls back to `config.thresholds.auto_merge`.
    let strict = er_cli::ResolvedMember {
        name: "default".to_string(),
        model_version: "v0001".to_string(),
        tf_snapshot_id: "01JWMDTFSNAP00000000000001".to_string(),
        threshold: 1.1,
    };
    session
        .execute_batch(&format!(
            "update lake.main.runs set resolved_ensemble = '{}' \
             where id = '01PERMEMBER000000000BASE00'",
            serde_json::to_string(&vec![strict]).unwrap()
        ))
        .unwrap();
    er_cli::run_reconcile(
        &session,
        &config,
        "01PERMEMBER000000000BASE00",
        "2026-02-01 00:00:00",
    )
    .unwrap();

    let singletons = partition(&membership_rows(&session));
    assert_ne!(
        baseline, singletons,
        "a threshold no edge can clear must change the partition; reconcile is \
         still reading the corpus-wide number"
    );
    assert!(
        singletons.iter().all(|group| group.len() == 1),
        "no edge clears 1.1, so every record is its own entity; got {} groups \
         with sizes {:?}",
        singletons.len(),
        singletons.iter().map(BTreeSet::len).collect::<Vec<_>>()
    );

    // And an identity the resolved ensemble does NOT name contributes nothing:
    // the join drops it, which is `retire_other_models`' protection applied at
    // read time.
    let other = er_cli::ResolvedMember {
        name: "default".to_string(),
        model_version: "not-the-model".to_string(),
        tf_snapshot_id: "not-the-snapshot".to_string(),
        threshold: 0.0,
    };
    session
        .execute_batch(&format!(
            "update lake.main.runs set resolved_ensemble = '{}' \
             where id = '01PERMEMBER000000000BASE00'",
            serde_json::to_string(&vec![other]).unwrap()
        ))
        .unwrap();
    er_cli::run_reconcile(
        &session,
        &config,
        "01PERMEMBER000000000BASE00",
        "2026-03-01 00:00:00",
    )
    .unwrap();
    assert!(
        partition(&membership_rows(&session))
            .iter()
            .all(|group| group.len() == 1),
        "rows from an identity the run is not scoring with must not cluster, \
         even at threshold 0"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A `then_run` cascade scores strictly fewer pairs and produces the SAME
/// edges (E5b-2d).
///
/// Both halves matter, and the second is the one that justifies the first.
/// E5b-2c worked out on paper that `and_run` and `then_run` cannot differ —
/// a pair a later member matches that an earlier one already matched adds
/// nothing to a union — which makes the cascade PURELY a cost lever. A cost
/// lever that quietly changed the answer would be the worst of both, so the
/// equivalence is asserted rather than argued.
///
/// The saving is real because the cut sits between BLOCKING and SCORING:
/// scoring is the expensive half, and `run_predict_chunked` already
/// establishes that scoring a subset of blocked pairs is a supported shape.
/// Filtering after prediction would give the same edges and no saving at all.
///
/// **The STRICT member goes first and the LOOSE one second, and that ordering
/// is what makes the test mean anything.** With the loose member first, the
/// strict one can only ever match a SUBSET of what the loose one already
/// matched — so it contributes no edge of its own, the partition is the loose
/// member's either way, and "the same edges" holds however much the cascade
/// over-cuts. That version PASSED with the cut predicate sabotaged. With the
/// loose member second it contributes edges the strict one missed, so a
/// cascade that over-cuts loses them and the partition shrinks.
#[test]
fn a_cascade_scores_fewer_pairs_for_the_same_edges() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");

    // Two universes over the same corpus and the same two members; only the
    // second member's `mode` differs.
    let run = |tag: &str, mode: er_config::CombineMode| {
        let (session, mut config, tmp) = open_seeded_lake(tag);
        config.models = vec![
            er_config::ModelSpec {
                name: "strict".to_string(),
                // ABOVE several of its own scores (which span 0.9982-1.0), so
                // this member SCORES pairs it does not MATCH. That is what
                // makes an over-cutting cascade observable at all: a cascade
                // may only skip pairs an earlier member MATCHED, and with no
                // scored-but-unmatched pairs the correct predicate and a
                // broken one select the same rows. Measured from the fixture,
                // not guessed — two earlier versions of this test passed while
                // sabotaged because they were guessed.
                threshold: Some(0.9999),
                mode: er_config::CombineMode::AndRun,
            },
            er_config::ModelSpec {
                name: "loose".to_string(),
                // A LOWER threshold, so this member contributes edges the
                // strict one does not. Without it the two agree above
                // `auto_merge` on this fixture and the equivalence assertion
                // is vacuous — both an over-cutting cascade and a correct one
                // produce the same edge set, which is how the first two
                // versions of this test passed while sabotaged.
                threshold: Some(0.70),
                mode,
            },
        ];
        let mut strict: serde_json::Value = serde_json::from_str(&model_json).unwrap();
        strict["probability_two_random_records_match"] = serde_json::json!(1.0e-9);
        let strict_json = strict.to_string();
        let strict_tf = tmp.join("strict.tf.csv");
        rekey_tf(
            &tf_csv,
            &strict_tf,
            "v0002-strict",
            "01JWMDTFSNAP00000000000002",
        );
        let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
            .iter()
            .filter_map(|src| {
                std::fs::read_to_string(repo_fixture(&format!("incremental_batch/base/{src}.csv")))
                    .ok()
                    .map(|csv| ((*src).to_string(), csv))
            })
            .collect();
        let members = [
            er_cli::EnsembleMember {
                model: er_cli::MatchModel {
                    settings_json: &strict_json,
                    tf_csv_path: &strict_tf,
                    model_version: "v0002-strict",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000002",
                },
                name: "strict",
            },
            er_cli::EnsembleMember {
                model: er_cli::MatchModel {
                    settings_json: &model_json,
                    tf_csv_path: std::path::Path::new(&tf_csv),
                    model_version: "v0001",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000001",
                },
                name: "loose",
            },
        ];
        er_cli::run_all_ensemble(
            &session,
            &config,
            &er_cli::PipelineInputs {
                mode: "full",
                rebuild_reason: None,
                segment: None,
                lexicon: &lexicon_pairs(),
                ignore_words: &[],
                deliveries: &deliveries,
                model: &members[0].model,
                run_id: "01CASCADE00000000000RUN000",
                ingested_at: "2026-01-01 00:00:00",
                scored_at: "2026-01-01 00:00:00",
                run_at: "2026-01-01 00:00:00",
            },
            &members,
        )
        .unwrap();
        // How many pairs the SECOND (loose) member ended up with a score row
        // for — the observable proxy for how many it scored, since a cascaded
        // member writes no row for a pair it never looked at.
        let scored: i64 = session
            .query_strings(&format!(
                "select count(*) from {} where model_version = 'v0001'",
                er_cli::MATCH_SCORES
            ))
            .unwrap()[0][0]
            .parse()
            .unwrap();
        // The UNION EDGE SET, which is literally what the claim is about:
        // every pair any member scored at or above the auto-merge threshold.
        // Asserting on the PARTITION instead was vacuous on this fixture —
        // connected components is coarse enough that both members produce the
        // same grouping, so the sabotaged cut passed. The edge set is the
        // finest observable the claim is actually made about.
        let edges: BTreeSet<(String, String)> = session
            .query_strings(&format!(
                "select distinct rec_a_key, rec_b_key from {scores} \
                 where is_active and ( \
                   (model_version = 'v0002-strict' and match_probability >= 0.9999) \
                   or (model_version = 'v0001' and match_probability >= 0.70) \
                 )",
                scores = er_cli::MATCH_SCORES
            ))
            .unwrap()
            .into_iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect();
        let _ = std::fs::remove_dir_all(&tmp);
        (scored, edges)
    };

    let (and_run_scored, and_run_edges) = run("cascade_and", er_config::CombineMode::AndRun);
    let (then_run_scored, then_run_edges) = run("cascade_then", er_config::CombineMode::ThenRun);

    assert!(
        and_run_scored > 0,
        "precondition: the second (loose) member scored something without a cascade"
    );
    assert!(
        then_run_scored < and_run_scored,
        "a cascade must score STRICTLY fewer pairs, or declaring `then_run` \
         bought nothing: {then_run_scored} vs {and_run_scored}"
    );
    assert!(
        !and_run_edges.is_empty(),
        "precondition: the ensemble produced edges at all"
    );
    assert_eq!(
        and_run_edges,
        then_run_edges,
        "the cascade is a cost lever, not a semantic one — a pair the second \
         member matches that the first already matched adds nothing to a \
         union, so the EDGE SET must be identical; \
         only-and_run={:?} only-then_run={:?}",
        and_run_edges
            .difference(&then_run_edges)
            .collect::<Vec<_>>(),
        then_run_edges
            .difference(&and_run_edges)
            .collect::<Vec<_>>(),
    );
}

/// A two-member ensemble, driven through a scenario phase in the given mode.
///
/// The strict member is the committed model with its prior lowered and its TF
/// rows re-keyed onto its own identity — test-local, so no committed fixture is
/// rebaselined, and it is what makes the two members genuinely different rather
/// than the same model under two names.
struct EnsemblePhase<'a> {
    tmp: &'a std::path::Path,
    scenario: &'a str,
    phase: &'a str,
    run_id: &'a str,
    ts: &'a str,
    mode: &'a str,
}

fn run_ensemble_phase(session: &Session, config: &Config, p: &EnsemblePhase) {
    let EnsemblePhase {
        tmp,
        scenario,
        phase,
        run_id,
        ts,
        mode,
    } = *p;
    let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
        .iter()
        .filter_map(|s| {
            std::fs::read_to_string(repo_fixture(&format!("{scenario}/{phase}/{s}.csv")))
                .ok()
                .map(|csv| ((*s).to_string(), csv))
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let mut strict: serde_json::Value = serde_json::from_str(&model_json).unwrap();
    strict["probability_two_random_records_match"] = serde_json::json!(1.0e-9);
    let strict_json = strict.to_string();
    let strict_tf = tmp.join("strict.tf.csv");
    rekey_tf(
        &tf_csv,
        &strict_tf,
        "v0002-strict",
        "01JWMDTFSNAP00000000000002",
    );
    let members = [
        er_cli::EnsembleMember {
            model: er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            name: "loose",
        },
        er_cli::EnsembleMember {
            model: er_cli::MatchModel {
                settings_json: &strict_json,
                tf_csv_path: &strict_tf,
                model_version: "v0002-strict",
                tf_snapshot_id: "01JWMDTFSNAP00000000000002",
            },
            name: "strict",
        },
    ];
    er_cli::run_all_ensemble(
        session,
        config,
        &er_cli::PipelineInputs {
            mode,
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon_pairs(),
            ignore_words: &[],
            deliveries: &deliveries,
            model: &members[0].model,
            run_id,
            ingested_at: ts,
            scored_at: ts,
            run_at: ts,
        },
        &members,
    )
    .unwrap();
}

/// Active scores keyed by (pair, MODEL), for comparing ensemble universes.
///
/// `active_scores` keys by the pair alone, which is unambiguous only while one
/// model scores. An ensemble writes one row per member per pair, so that map
/// keeps whichever row the scan happened to reach last — and since the ORDER BY
/// does not mention the model, which member wins varies between two runs over
/// the same data. A comparison built on it reports a difference whenever the
/// two universes happened to order their members differently, which is a
/// property of the scan rather than of the scores.
fn active_scores_by_model(session: &Session) -> BTreeMap<(String, String, String), String> {
    session
        .query_strings(&format!(
            "select rec_a_key, rec_b_key, model_version, cast(match_probability as varchar)
             from {} where is_active order by rec_a_key, rec_b_key, model_version",
            er_cli::MATCH_SCORES
        ))
        .unwrap()
        .into_iter()
        .map(|r| ((r[0].clone(), r[1].clone(), r[2].clone()), r[3].clone()))
        .collect()
}

/// Every model identity in the scored-record ledger, with its row count.
fn ledger_identities(session: &Session) -> Vec<(String, i64)> {
    session
        .query_strings(
            "select model_version, cast(count(*) as varchar) from lake.main.scored_records \
             group by model_version order by model_version",
        )
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].parse().unwrap()))
        .collect()
}

/// An ensemble's INCREMENTAL pass must land exactly where a full rerun would
/// (E5b-2b).
///
/// This is the obligation E5b-2 could not discharge, and it deliberately
/// mirrors `an_incremental_batch_lands_where_a_full_rerun_would` so the two
/// read as one property with and without an ensemble.
///
/// Three things had to change for it to be true, each of which this test fails
/// without:
///
/// 1. The ledger is keyed per (record, model identity). It was keyed on
///    `record_key` alone, and `sync_scored_ledger` runs once per member — so
///    the second member's sync rewrote the first member's rows to its own
///    identity, and a two-member pass ended with a ledger claiming only the
///    last member had scored anything.
/// 2. The delta filters by the member's identity. Without it a record scored
///    by `loose` counts as scored for `strict`, so `strict` never sees it and
///    the pair stays unscored under `strict` forever.
/// 3. The reuse gate asks whether THIS member has scored, not whether the
///    ledger holds exactly one identity — which for an ensemble is never true.
#[test]
fn an_ensembles_incremental_batch_lands_where_a_full_rerun_would() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    // Universe A — base, then the batch INCREMENTALLY, both members.
    let (sa, config, tmp_a) = open_seeded_lake("ens_inc_eq_a");
    run_ensemble_phase(
        &sa,
        &config,
        &EnsemblePhase {
            tmp: &tmp_a,
            scenario: "incremental_batch",
            phase: "base",
            run_id: "01ENSINCA00000000000BASE00",
            ts: "2026-01-01 00:00:00",
            mode: "full",
        },
    );

    // After a FULL two-member pass both identities must be in the ledger, with
    // the same record count: this is the assertion a record-keyed ledger fails
    // outright, and it has to hold before the incremental pass can mean
    // anything.
    let after_full = ledger_identities(&sa);
    assert_eq!(
        after_full
            .iter()
            .map(|(m, _)| m.as_str())
            .collect::<Vec<_>>(),
        vec!["v0001", "v0002-strict"],
        "a two-member full pass must leave BOTH members in the ledger; got {after_full:?}"
    );
    assert_eq!(
        after_full[0].1, after_full[1].1,
        "both members scored the same corpus, so both must claim the same \
         number of records; got {after_full:?}"
    );
    assert!(after_full[0].1 > 0, "precondition: something was scored");

    run_ensemble_phase(
        &sa,
        &config,
        &EnsemblePhase {
            tmp: &tmp_a,
            scenario: "incremental_batch",
            phase: "batch",
            run_id: "01ENSINCA0000000000BATCH00",
            ts: "2026-06-01 00:00:00",
            mode: "incremental",
        },
    );
    let scores_a = active_scores_by_model(&sa);
    let partition_a = partition(&membership_rows(&sa));
    let after_batch = ledger_identities(&sa);

    // Equivalence alone does not prove the cheap path RAN: a reuse gate that
    // fell back to a full pass every time would satisfy every assertion below
    // while comparing full against full. So drive one more incremental pass
    // over the unchanged corpus and read what each member actually did.
    let deltas = {
        let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
        let tf_csv = repo_fixture("model_test_v1.tf.csv");
        let mut strict: serde_json::Value = serde_json::from_str(&model_json).unwrap();
        strict["probability_two_random_records_match"] = serde_json::json!(1.0e-9);
        let strict_json = strict.to_string();
        let strict_tf = tmp_a.join("strict.tf.csv");
        let members = [
            er_cli::EnsembleMember {
                model: er_cli::MatchModel {
                    settings_json: &model_json,
                    tf_csv_path: std::path::Path::new(&tf_csv),
                    model_version: "v0001",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000001",
                },
                name: "loose",
            },
            er_cli::EnsembleMember {
                model: er_cli::MatchModel {
                    settings_json: &strict_json,
                    tf_csv_path: &strict_tf,
                    model_version: "v0002-strict",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000002",
                },
                name: "strict",
            },
        ];
        er_cli::run_match_ensemble_incremental(
            &sa,
            &config,
            &members,
            config.thresholds.review_low,
            "01ENSINCA000000000000NOOP0",
            "2026-07-01 00:00:00",
            None,
        )
        .unwrap()
    };
    assert_eq!(deltas.len(), 2, "one delta per member");
    for (member, delta) in ["loose", "strict"].iter().zip(&deltas) {
        assert_eq!(
            delta.mode,
            er_versions::MODE_INCREMENTAL,
            "member '{member}' took the FULL path, so the equivalence above \
             compared full against full and proves nothing about reuse \
             ({:?})",
            delta.full_reason
        );
        assert_eq!(
            delta.delta_records, 0,
            "nothing changed since the last pass, so member '{member}' had \
             nothing to rescore; a non-zero delta means its ledger does not \
             cover what it scored"
        );
        assert!(
            delta.corpus_records > 0,
            "precondition: member '{member}' sees a corpus"
        );
    }

    // Universe B — the same corpus, scored whole, both members.
    let (sb, _, tmp_b) = open_seeded_lake("ens_inc_eq_b");
    run_ensemble_phase(
        &sb,
        &config,
        &EnsemblePhase {
            tmp: &tmp_b,
            scenario: "incremental_batch",
            phase: "base",
            run_id: "01ENSINCB00000000000BASE00",
            ts: "2026-01-01 00:00:00",
            mode: "full",
        },
    );
    run_ensemble_phase(
        &sb,
        &config,
        &EnsemblePhase {
            tmp: &tmp_b,
            scenario: "incremental_batch",
            phase: "batch",
            run_id: "01ENSINCB0000000000BATCH00",
            ts: "2026-06-01 00:00:00",
            mode: "full",
        },
    );
    let scores_b = active_scores_by_model(&sb);
    let partition_b = partition(&membership_rows(&sb));

    assert!(
        !scores_b.is_empty(),
        "precondition: the full ensemble run scored something"
    );
    // The pair SETS first: a pair missing under one member and a pair scored
    // differently are different bugs, and the key diff names which happened.
    // A missing-identity-filter delta shows up here as pairs present only in
    // the full universe, under `v0002-strict`.
    let keys_a: BTreeSet<_> = scores_a.keys().collect();
    let keys_b: BTreeSet<_> = scores_b.keys().collect();
    assert_eq!(
        keys_a,
        keys_b,
        "an ensemble's incremental and full passes disagree on WHICH pairs are \
         scored; only-incremental={:?} only-full={:?}",
        keys_a.difference(&keys_b).collect::<Vec<_>>(),
        keys_b.difference(&keys_a).collect::<Vec<_>>(),
    );
    assert_eq!(
        scores_a, scores_b,
        "an ensemble's incremental and full passes agree on the pairs but not \
         their probabilities"
    );
    assert_eq!(
        partition_a, partition_b,
        "an ensemble's incremental and full passes produce different entities"
    );
    assert_eq!(
        after_batch,
        ledger_identities(&sb),
        "the ledger after an incremental batch must describe the same coverage \
         a full rerun leaves"
    );

    let _ = std::fs::remove_dir_all(&tmp_a);
    let _ = std::fs::remove_dir_all(&tmp_b);
}

#[test]
fn an_ensemble_scores_every_member_and_retires_none_of_them() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("ensemble_union");
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");

    // A second member whose prior is lowered, so it clears fewer pairs: the
    // union must then be the LOOSE member's edge set, and the strict member's
    // rows must still be there to be read.
    let mut strict: serde_json::Value = serde_json::from_str(&model_json).unwrap();
    strict["probability_two_random_records_match"] = serde_json::json!(1.0e-9);
    let strict_json = strict.to_string();
    let strict_tf = tmp.join("strict.tf.csv");
    rekey_tf(
        &repo_fixture("model_test_v1.tf.csv"),
        &strict_tf,
        "v0002-strict",
        "01JWMDTFSNAP00000000000002",
    );

    let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
        .iter()
        .filter_map(|s| {
            std::fs::read_to_string(repo_fixture(&format!("incremental_batch/base/{s}.csv")))
                .ok()
                .map(|csv| ((*s).to_string(), csv))
        })
        .collect();
    let members = [
        er_cli::EnsembleMember {
            model: er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            name: "loose",
        },
        er_cli::EnsembleMember {
            model: er_cli::MatchModel {
                settings_json: &strict_json,
                tf_csv_path: &strict_tf,
                model_version: "v0002-strict",
                tf_snapshot_id: "01JWMDTFSNAP00000000000002",
            },
            name: "strict",
        },
    ];
    er_cli::run_all_ensemble(
        &session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon_pairs(),
            ignore_words: &[],
            deliveries: &deliveries,
            model: &members[0].model,
            run_id: "01ENSEMBLE0000000000UNION0",
            ingested_at: "2026-01-01 00:00:00",
            scored_at: "2026-01-01 00:00:00",
            run_at: "2026-01-01 00:00:00",
        },
        &members,
    )
    .unwrap();

    // Both members are present and ACTIVE. This is the assertion that fails if
    // the live set is passed per member rather than whole.
    let by_model: Vec<(String, String)> = session
        .query_strings(&format!(
            "select model_version, cast(count(*) as varchar) from {} \
             where is_active group by model_version order by model_version",
            er_cli::MATCH_SCORES
        ))
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let names: Vec<&str> = by_model.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(
        names,
        vec!["v0001", "v0002-strict"],
        "both members must stay active; got {by_model:?}"
    );
    let strict_rows: i64 = by_model[1].1.parse().unwrap();
    let loose_rows: i64 = by_model[0].1.parse().unwrap();
    assert!(
        strict_rows > 0 && loose_rows > 0,
        "each member scored something: {by_model:?}"
    );
    assert!(
        strict_rows < loose_rows,
        "the lowered prior must clear fewer pairs ({strict_rows} vs {loose_rows}), or this \
         test is not comparing two different models"
    );

    // The run ledger records the ENSEMBLE, so a change to either member moves
    // the drift fingerprint.
    assert_eq!(
        run_identity(&session),
        vec![(
            "loose=v0001+strict=v0002-strict".to_string(),
            "loose=01JWMDTFSNAP00000000000001+strict=01JWMDTFSNAP00000000000002".to_string()
        )],
        "the ledger must name every member"
    );

    drop(session);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// `(model_version, tf_snapshot_id)` as the run ledger recorded it.
fn run_identity(session: &Session) -> Vec<(String, String)> {
    session
        .query_strings(&format!(
            "select coalesce(model_version, ''), coalesce(tf_snapshot_id, '') from {} \
             order by started_at",
            er_cli::RUNS
        ))
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect()
}

/// Copy a frozen-TF snapshot onto a different `(model_version, tf_snapshot_id)`.
/// Needed because the snapshot is keyed by identity and a member with no rows
/// scores with every TF adjustment silently dropped — which
/// `run_match_ensemble` now refuses.
fn rekey_tf(src: &str, dest: &std::path::Path, model_version: &str, tf_snapshot_id: &str) {
    let base = std::fs::read_to_string(src).unwrap();
    let mut out = String::with_capacity(base.len());
    for (i, line) in base.lines().enumerate() {
        if i == 0 || line.is_empty() {
            out.push_str(line);
        } else {
            let rest = line.splitn(3, ',').nth(2).unwrap_or_default();
            out.push_str(model_version);
            out.push(',');
            out.push_str(tf_snapshot_id);
            out.push(',');
            out.push_str(rest);
        }
        out.push('\n');
    }
    std::fs::write(dest, &out).unwrap();
}

/// E9b: a delivery's receipt says how its records landed against the corpus —
/// matched, gray-band, or genuinely new.
///
/// The counts are derived from scores the run ALREADY produced, so the property
/// worth pinning is that they reconcile with the receipt's own landing
/// breakdown: every record the delivery newly landed gets exactly one verdict,
/// so `matched + review + unmatched == new + changed + resurrected`. An
/// unchanged re-delivery is excluded by construction (`int_std_records` stamps
/// `ingest_batch_id` with the batch that landed the CURRENT content version),
/// which is right: it was screened when it first landed.
#[test]
fn a_delivery_is_screened_against_the_corpus() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = open_seeded_lake("screening");
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "base",
        "01SCREEN0000000000000BASE0",
        "2026-01-01 00:00:00",
        "full",
    );

    let receipts = screening_receipts(&session);
    assert!(
        !receipts.is_empty(),
        "the base delivery wrote receipts to screen"
    );
    for (source, landed, matched, review, unmatched, screened) in &receipts {
        assert!(
            screened,
            "{source}: a delivery that landed records must be screened"
        );
        assert_eq!(
            matched + review + unmatched,
            *landed,
            "{source}: every newly landed record gets exactly one verdict \
             ({matched} matched + {review} review + {unmatched} new vs {landed} landed)"
        );
    }

    // base_10 resolves 23 records into 10 entities, so the corpus is mostly
    // duplicates — the screening must SEE that rather than calling everything
    // new, which is the failure mode of a screen that never joined the scores.
    let total_matched: i64 = receipts.iter().map(|r| r.2).sum();
    assert!(
        total_matched > 0,
        "a corpus that resolves 23 records to 10 entities has matches to find: {receipts:?}"
    );

    // The second phase re-delivers the same sources with some rows changed.
    // Records whose content did not move keep their old batch id, so they are
    // not re-screened — the receipt covers what THIS delivery landed, not the
    // corpus.
    run_all_phase(
        &session,
        &config,
        "incremental_batch",
        "batch",
        "01SCREEN000000000000BATCH0",
        "2026-02-01 00:00:00",
        "incremental",
    );
    let after = screening_receipts(&session);
    assert!(
        after.len() > receipts.len(),
        "the second delivery wrote its own receipts"
    );
    for (source, landed, matched, review, unmatched, screened) in &after {
        assert!(screened, "{source}: every delivery is screened");
        assert_eq!(
            matched + review + unmatched,
            *landed,
            "{source}: the verdicts still account for exactly the landed records"
        );
    }

    drop(session);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Per receipt: `(source, newly landed, matched, review, unmatched, screened)`.
/// "Newly landed" is new + changed + resurrected — the records that carry this
/// batch id in the standardized corpus, which is exactly what gets screened.
fn screening_receipts(session: &Session) -> Vec<(String, i64, i64, i64, i64, bool)> {
    session
        .query_strings(&format!(
            "select source_system,
                    cast(new_count + changed_count + resurrected_count as varchar),
                    cast(coalesce(matched_count, -1) as varchar),
                    cast(coalesce(review_count, -1) as varchar),
                    cast(coalesce(unmatched_count, -1) as varchar),
                    cast(screened_at is not null as varchar)
               from {}
              where new_count + changed_count + resurrected_count > 0
              order by id",
            er_cli::INGEST_BATCHES
        ))
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                r[0].clone(),
                r[1].parse().unwrap(),
                r[2].parse().unwrap(),
                r[3].parse().unwrap(),
                r[4].parse().unwrap(),
                r[5] == "true",
            )
        })
        .collect()
}

/// `(m, u, prior)` from a trained settings document, keyed by comparison and
/// level so a diff names which level moved rather than just "the model".
/// The learned probabilities of a trained settings document, keyed by
/// comparison and level so a mismatch names which level moved.
struct Probabilities {
    m: Vec<(String, Option<f64>)>,
    u: Vec<(String, Option<f64>)>,
    prior: Option<f64>,
}

fn probabilities(model_json: &str) -> Probabilities {
    let doc: serde_json::Value = serde_json::from_str(model_json).expect("a settings document");
    let mut m = Vec::new();
    let mut u = Vec::new();
    for comparison in doc["comparisons"].as_array().into_iter().flatten() {
        let column = comparison["output_column_name"].as_str().unwrap_or("?");
        for (index, level) in comparison["comparison_levels"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let key = format!("{column}[{index}]");
            m.push((key.clone(), level["m_probability"].as_f64()));
            u.push((key, level["u_probability"].as_f64()));
        }
    }
    Probabilities {
        m,
        u,
        prior: doc["probability_two_random_records_match"].as_f64(),
    }
}

/// Train once, returning the settings document.
fn train_once(
    session: &Session,
    tmp: &std::path::Path,
    tag: &str,
    match_labels: &[(String, String)],
) -> String {
    let template = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let out_model = tmp.join(format!("{tag}.model.json"));
    let out_tf = tmp.join(format!("{tag}.tf.csv"));
    er_cli::run_train(
        session,
        &er_cli::TrainInputs {
            template_settings_json: &template,
            deterministic_rules: &[r#"l."email" = r."email""#.to_string()],
            em_rules: &[r#"l."given_name" = r."given_name""#.to_string()],
            recall: 0.9,
            u_max_pairs: 1e7,
            model_version: "vlabels",
            tf_snapshot_id: "01LABELSNAP000000000000001",
            match_labels,
            entity_type: er_config::EntityType::Person,
        },
        &out_model,
        &out_tf,
    )
    .unwrap();
    std::fs::read_to_string(&out_model).unwrap()
}

/// The tenant's own verdicts estimate `m`, and `m` only.
///
/// `dedupe-core::training::m_from_labels` has existed since the start with no
/// caller outside `dedupe-cli` and its own golden tests. What it needs is a
/// labels table, and until E10b there was no way to produce a label at all.
///
/// Two claims, and the second is the one that makes the first safe to ship:
///
///  * an EMPTY label set must leave the run byte-identical, so the label path
///    is additive rather than a change to how every existing tenant trains;
///  * labels must move `m` and **nothing else** — `u` and the prior come from
///    random sampling and EM, and a tenant's verdicts say nothing about how
///    often two RANDOM records agree. The module doc claims exactly this
///    ("Only m is trained"); this asserts it rather than trusting it.
#[test]
fn labels_estimate_m_and_only_m() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, _config, tmp) = standardized_lake("mlabels");

    let baseline = train_once(&session, &tmp, "baseline", &[]);
    let repeat = train_once(&session, &tmp, "repeat", &[]);
    assert_eq!(
        baseline, repeat,
        "training is deterministic, so two runs with no labels must agree — if this fails the \
         comparison below cannot distinguish the label path from run-to-run noise"
    );

    // Genuine matches from base_10's expected membership: entity E1 is
    // {billing:B001, crm:C001, crm:C009, webforms:W001}. Matches ONLY — the
    // estimator counts every pair it is given as a match.
    let labels = vec![
        ("billing:B001".to_string(), "crm:C001".to_string()),
        ("crm:C001".to_string(), "crm:C009".to_string()),
        ("billing:B001".to_string(), "webforms:W001".to_string()),
    ];
    let labelled = train_once(&session, &tmp, "labelled", &labels);

    let base = probabilities(&baseline);
    let lab = probabilities(&labelled);

    assert_eq!(
        base.u, lab.u,
        "u is estimated by random sampling and must be untouched by labels: a verdict says \
         which records MATCH, never how often two random records agree"
    );
    assert_eq!(
        base.prior, lab.prior,
        "the prior must be untouched by labels for the same reason"
    );
    assert_ne!(
        base.m, lab.m,
        "m must change, or the label path is not wired: the estimator was called and its \
         result discarded, which is indistinguishable from not calling it"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The §9.3 determinism gate (batch-orchestration-design) at the lake tier:
/// `match_scores` written at six DuckDB threads must render byte-identically
/// to one thread over the same corpus and model, or `match` keeps `threads =
/// 1` by policy. Two isolated lakes, identical seeding, probabilities
/// compared in their VARCHAR rendering — the same oracle `active_scores`
/// gives every other scoring assertion here.
#[test]
fn match_scores_are_byte_identical_at_one_and_six_threads() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let one = scores_at_threads("thr1", 1);
    let six = scores_at_threads("thr6", 6);
    assert!(
        !one.is_empty(),
        "the corpus scored nothing — the probe is vacuous"
    );
    assert_eq!(
        one, six,
        "six-thread match diverged from one thread: the stage is not \
         order-stable and must keep threads = 1 (batch-orchestration-design \
         §9.3)"
    );
}

fn scores_at_threads(tag: &str, threads: u32) -> BTreeMap<(String, String), String> {
    let tmp = std::env::temp_dir().join(format!("er_cli_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();

    // er_cli::open_lake pins one thread (SessionOptions::deterministic); this
    // is the experiment's seam, built the same way with the thread knob.
    let mut session = Session::open_in_memory(
        dedupe_core::session::SessionOptions::deterministic()
            .with_threads(threads)
            .with_baked_extensions(),
    )
    .unwrap();
    session
        .attach_ducklake(&dedupe_core::session::ducklake::DuckLakeConfig {
            metadata: catalog,
            data_path: Some(data_path),
            ..dedupe_core::session::ducklake::DuckLakeConfig::default()
        })
        .unwrap();

    let config = load_config_str(include_str!("fixtures/test.yaml")).unwrap();
    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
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
    match_model(&session);
    active_scores(&session)
}

/// Count rows in a lake relation, for the cache assertions below.
/// `count(*)` over one relation under a predicate.
fn lake_count_where(session: &Session, relation: &str, predicate: &str) -> i64 {
    session
        .query_strings(&format!(
            "select count(*) from lake.main.{relation} where {predicate}"
        ))
        .unwrap()[0][0]
        .parse()
        .unwrap()
}

fn lake_count(session: &Session, relation: &str) -> i64 {
    session
        .query_strings(&format!("select count(*) from lake.main.{relation}"))
        .unwrap()[0][0]
        .parse()
        .unwrap()
}

#[test]
fn profile_persists_a_corpus_stage_and_caches_it() {
    if !enabled() {
        return;
    }
    let (session, _config, _tmp) = standardized_lake("profile_cache");

    let first = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-03 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();

    assert_eq!(first.subject, "standardized");
    assert_eq!(
        first.source_system,
        er_cli::profile::NO_SOURCE,
        "the standardized corpus is not source-scoped"
    );
    assert!(first.row_count > 0, "base_10 standardizes to some rows");
    assert!(
        first.columns.iter().any(|c| c.column_name == "email"),
        "the canonical attributes should be profiled, got {:?}",
        first
            .columns
            .iter()
            .map(|c| &c.column_name)
            .collect::<Vec<_>>()
    );

    let runs = lake_count(&session, "profile_runs");
    let cols = lake_count(&session, "column_profiles");
    assert_eq!(runs, 1);
    assert_eq!(
        cols,
        i64::try_from(first.columns.len()).unwrap(),
        "one column_profiles row per profiled column"
    );

    // THE CACHE CLAIM: re-profiling the same snapshot at the same tier must
    // rewrite the same rows, not append a second copy. If the natural key or
    // the MERGE were wrong, these counts would double and every view of a
    // profile would show it twice.
    let second = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-04 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();
    assert_eq!(
        second.profile_run_id, first.profile_run_id,
        "the same subject/snapshot/tier is the same profile run"
    );
    assert_eq!(
        lake_count(&session, "profile_runs"),
        runs,
        "runs must not grow"
    );
    assert_eq!(
        lake_count(&session, "column_profiles"),
        cols,
        "column profiles must not grow"
    );

    // A different tier is a different profile, not an overwrite of the first.
    er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 2,
            options: &dedupe_core::profile::ProfileOptions::default(),
            account: false,
            captured_at: "2026-01-05 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();
    assert_eq!(
        lake_count(&session, "profile_runs"),
        runs + 1,
        "tier is part of the key, so tier 2 is its own row"
    );
}

#[test]
fn profile_reads_the_delivered_payload_before_any_mapping() {
    if !enabled() {
        return;
    }
    let (session, _config, _tmp) = standardized_lake("profile_raw");

    let raw = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Raw,
            source: Some("crm"),
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-03 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();

    assert_eq!(raw.source_system, "crm");
    let names: Vec<&str> = raw.columns.iter().map(|c| c.column_name.as_str()).collect();
    // The delivered CSV's OWN header names, not the canonical attributes — this
    // is the whole point of the raw subject: it can show columns nobody mapped,
    // which config by definition cannot name.
    assert!(
        names.contains(&"crm_id"),
        "expected the delivered source's own columns, got {names:?}"
    );
    assert!(
        !names.contains(&"given_name"),
        "canonical attributes belong to the standardized subject, got {names:?}"
    );
    assert!(
        raw.columns.iter().all(|c| c.fill_rate.is_some()),
        "every delivered column gets a fill rate"
    );

    // Raw and standardized are separate cache entries for the same snapshot,
    // because subject is part of the key.
    er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions::default(),
            account: false,
            captured_at: "2026-01-03 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();
    assert_eq!(lake_count(&session, "profile_runs"), 2);
}

/// #1612: a raw profile judges the source's LATEST delivery against the record
/// key its mapping names. A key repeating inside one delivery is a blocking
/// finding, with the keys counted and never listed; and re-profiling the same
/// rows under a different key clears the finding instead of leaving it
/// attached to the run.
#[test]
fn a_raw_profile_checks_the_latest_delivery_against_the_record_key() {
    if !enabled() {
        return;
    }
    let (session, config, _tmp) = standardized_lake("profile_grain");
    let base = std::fs::read_to_string(repo_fixture("base_10/base/crm.csv")).unwrap();
    let rows: Vec<&str> = base.lines().filter(|l| !l.is_empty()).collect();
    // Two keys delivered twice in one file, with different content so both
    // rows land.
    let again_1 = rows[1].replace("robert.chen@", "bob.chen@");
    let again_2 = rows[2].replace("priya.raghavan@", "p.raghavan@");
    assert_ne!(again_1, rows[1], "fixture shape");
    assert_ne!(again_2, rows[2], "fixture shape");
    let delivered = rows.len() - 1 + 2;
    let csv = format!("{}\n{again_1}\n{again_2}\n", rows.join("\n"));
    er_cli::run_ingest(
        &session,
        &config,
        "crm",
        &csv,
        "02BATCH00000000000000REPEAT",
        "2026-01-02 00:00:00",
        false,
    )
    .unwrap();

    let profile = |spec: &er_config::SourceSpec| {
        er_cli::profile::run_profile(
            &session,
            &er_cli::profile::ProfileInputs {
                subject: er_cli::profile::Subject::Raw,
                source: Some("crm"),
                tier: 1,
                options: &dedupe_core::profile::ProfileOptions {
                    exact_distinct: true,
                    sample: None,
                },
                account: false,
                captured_at: "2026-01-03 00:00:00",
                ingest_batch_id: None,
                grain: Some(er_cli::profile::SourceGrain {
                    entity_type: config.entity_type,
                    spec,
                }),
            },
        )
        .unwrap()
    };
    let spec = config.sources["crm"].clone();
    let report = profile(&spec);
    let repeated: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.code == "P013")
        .collect();
    assert_eq!(repeated.len(), 1, "{:?}", report.findings);
    let f = repeated[0];
    assert!(f.blocks, "a repeated key loses rows, so it blocks");
    assert_eq!(f.column_name, "crm_id");
    assert!(f.message.contains("2 key values"), "{}", f.message);
    assert!(
        f.message.contains(&format!("4 of {delivered} rows")),
        "only the LATEST delivery is judged: {}",
        f.message
    );
    for key in ["C001", "C002"] {
        assert!(
            !f.message.contains(key),
            "keys are counted, never listed: {}",
            f.message
        );
    }
    assert_eq!(
        lake_count_where(&session, "profile_findings", "code = 'P013'"),
        1,
        "the finding is stored with the profile"
    );
    let detail = session
        .query_strings(
            "select cast(detail as varchar) from lake.main.profile_findings where code = 'P013'",
        )
        .unwrap();
    for key in ["C001", "C002"] {
        assert!(!detail[0][0].contains(key), "nor stored: {}", detail[0][0]);
    }

    // The same rows keyed by email, which is unique in that delivery: the run
    // is the same (same corpus digest), and its P013 is gone, not left behind.
    let mut by_email = spec.clone();
    by_email.record_id_column = "email_address".to_string();
    let again = profile(&by_email);
    assert_eq!(
        again.profile_run_id, report.profile_run_id,
        "same rows, same run"
    );
    assert!(
        again.findings.iter().all(|f| f.code != "P013"),
        "{:?}",
        again.findings
    );
    assert_eq!(
        lake_count_where(&session, "profile_findings", "code = 'P013'"),
        0
    );
}

/// Profiling the GOLDEN subject — the post-resolution corpus.
///
/// This path was wired and never run. `Subject::Golden` had zero test coverage
/// anywhere: `lake_e2e` exercised `Standardized` and `Raw`, and `pg_profile`
/// posted `{"subject": "standardized"}` and `{"subject": "raw"}`, so the arm
/// that opens `golden_records` (or `acct_golden_records`) was dead code as far
/// as any gate could tell. That is the same shape as `train` sitting in
/// `SCHEDULABLE_KINDS` with no dispatcher arm — the reason
/// `dispatch_coverage.rs` exists.
///
/// It matters more than the usual untested branch, because profiling the golden
/// records is the whole reason the profiler takes a `subject` at all: the same
/// machinery answers "what did I import" and "what did resolution produce", and
/// the second question is the one asked after the expensive work is done.
///
/// `run_all_base` rather than `standardized_lake`, because golden records only
/// exist after a full resolve.
#[test]
fn profile_reads_the_resolved_corpus_not_only_the_standardized_one() {
    if !enabled() {
        return;
    }
    let (session, _config, _tmp) = run_all_base("profile_golden");

    // The premise: there is a resolved corpus to profile, and it is SMALLER
    // than the standardized one (base_10's ten people arrive as more rows
    // across three sources and resolve back down). Asserted so that a golden
    // profile silently reading the wrong relation cannot pass.
    let golden_rows = lake_count(&session, "golden_records");
    let std_rows = lake_count(&session, "int_std_records");
    assert!(golden_rows > 0, "the fixture must resolve to some entities");
    assert!(
        golden_rows < std_rows,
        "resolution should collapse rows: {golden_rows} golden vs {std_rows} standardized"
    );

    // `run_all` already auto-profiles — one raw profile per delivered source
    // plus the standardized corpus — so the interesting number is the DELTA,
    // not the total. Asserted rather than assumed: the first draft of this test
    // expected an empty table and found four, which is itself the evidence that
    // the auto-profile-on-delivery path runs inside a real pipeline.
    let before = lake_count(&session, "profile_runs");
    assert!(
        before > 0,
        "run_all should have auto-profiled the deliveries and the standardized corpus"
    );

    let report = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Golden,
            source: None,
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-04 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();

    assert_eq!(report.subject, "golden");
    assert_eq!(
        report.source_system,
        er_cli::profile::NO_SOURCE,
        "the resolved corpus is not source-scoped — it is what every source became"
    );
    assert_eq!(
        report.row_count, golden_rows,
        "the profile must describe the golden relation, not another stage"
    );
    assert!(
        report.columns.iter().any(|c| c.column_name == "email"),
        "golden records carry the surviving attributes: {:?}",
        report
            .columns
            .iter()
            .map(|c| &c.column_name)
            .collect::<Vec<_>>()
    );

    // It persists under its OWN natural key rather than overwriting a profile
    // of another stage: `subject` is part of that key, so the golden profile is
    // one new row even though the standardized corpus was already profiled.
    assert_eq!(
        lake_count(&session, "profile_runs"),
        before + 1,
        "the golden profile must be a new run, not a rewrite of another subject's"
    );

    // And the cache claim holds for this subject too — re-profiling the same
    // snapshot at the same tier rewrites the same row instead of appending.
    // Worth asserting per subject rather than once: the natural key is
    // (subject, source_system, snapshot, tier), so a key that silently dropped
    // `subject` would pass the standardized test and double every golden
    // profile.
    let again = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Golden,
            source: None,
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-05 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();
    assert_eq!(
        lake_count(&session, "profile_runs"),
        before + 1,
        "re-profiling the golden corpus is a MERGE, not an append"
    );
    assert_eq!(
        again.profile_run_id, report.profile_run_id,
        "and it is the same run row, so a stored profile keeps its handle"
    );
}

#[test]
fn profile_findings_name_the_columns_they_are_about() {
    if !enabled() {
        return;
    }
    let (session, _config, _tmp) = standardized_lake("profile_findings");

    let report = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-03 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();

    // base_10 is a small, deliberately messy corpus, so SOMETHING should be
    // worth saying about it. An empty findings list here would mean the registry
    // never runs, which is the failure mode a per-rule unit test cannot catch.
    assert!(
        !report.findings.is_empty(),
        "expected at least one finding over base_10's standardized corpus"
    );
    for finding in &report.findings {
        assert!(finding.code.starts_with('P'), "{finding:?}");
        assert!(!finding.message.is_empty(), "{finding:?}");
        assert!(
            report
                .columns
                .iter()
                .any(|c| c.column_name == finding.column_name)
                || finding.column_name.is_empty(),
            "finding {} names a column that was not profiled: {:?}",
            finding.code,
            finding.column_name
        );
    }
    assert_eq!(
        lake_count(&session, "profile_findings"),
        i64::try_from(report.findings.len()).unwrap(),
        "every reported finding is persisted"
    );
}

#[test]
fn tier_two_measures_candidate_blocking_keys() {
    if !enabled() {
        return;
    }
    let (session, _config, _tmp) = standardized_lake("profile_tier2");

    let tier1 = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-03 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();
    assert!(
        tier1.candidate_keys.is_empty(),
        "tier 1 is the cheap pass and must not pay for a GROUP BY per column"
    );
    assert_eq!(lake_count(&session, "candidate_keys"), 0, "nor write any");

    let tier2 = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 2,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-04 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();

    assert!(
        !tier2.candidate_keys.is_empty(),
        "tier 2 measures the plausible columns"
    );
    assert_eq!(
        lake_count(&session, "candidate_keys"),
        i64::try_from(tier2.candidate_keys.len()).unwrap(),
        "every measured key is persisted"
    );
    // Cheapest first, and every one internally consistent.
    let pairs: Vec<i64> = tier2
        .candidate_keys
        .iter()
        .map(|c| c.expected_pairs)
        .collect();
    let mut sorted = pairs.clone();
    sorted.sort_unstable();
    assert_eq!(pairs, sorted, "ranked cheapest first: {pairs:?}");
    for c in &tier2.candidate_keys {
        assert!(
            c.largest_block_pairs <= c.expected_pairs,
            "{:?}: one block cannot hold more pairs than the key generates",
            c.key_columns
        );
        assert!(
            c.covered_rows > 0,
            "{:?}: a measured key covers some rows",
            c.key_columns
        );
        assert!(
            (0.0..=1.0).contains(&c.pair_loss_from_nulls),
            "{:?}: pair loss {} is not a share",
            c.key_columns,
            c.pair_loss_from_nulls
        );
    }

    // Tier is part of the profile_runs key, so tier 1 and tier 2 are two rows
    // over the same data rather than one overwriting the other.
    assert_eq!(lake_count(&session, "profile_runs"), 2);
    assert_ne!(tier1.profile_run_id, tier2.profile_run_id);

    // Re-running tier 2 over unchanged data rewrites the same key rows.
    let again = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Standardized,
            source: None,
            tier: 2,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: false,
            captured_at: "2026-01-05 00:00:00",
            ingest_batch_id: None,
            grain: None,
        },
    )
    .unwrap();
    assert_eq!(again.profile_run_id, tier2.profile_run_id);
    assert_eq!(
        lake_count(&session, "candidate_keys"),
        i64::try_from(tier2.candidate_keys.len()).unwrap(),
        "a re-measure must not duplicate the key rows"
    );
}

/// Every delivery profiles itself, at the cheap tier, without being asked.
///
/// A profile's value is comparative — one describes a corpus, a series shows it
/// drifting — so the drift findings compare against the previous profile of the
/// same subject. Triggered only by hand there is rarely a previous one, which
/// makes those findings unreachable in practice rather than merely rare.
///
/// Two properties are asserted, and the second is the one that would otherwise
/// rot: the profile must name the delivery it describes, because
/// `profile_run.ingest_batch_id` spent its first two PRs claiming to be the
/// per-delivery cache key while nothing populated it at all.
#[test]
fn ingesting_a_delivery_profiles_it_automatically() {
    if !enabled() {
        return;
    }
    let (session, config, tmp) = open_seeded_lake("auto_profile");

    let run_id = "01AUTOPROFILE000000000001";
    let deliveries: Vec<(String, String)> = ["crm", "billing"]
        .iter()
        .map(|s| {
            let csv =
                std::fs::read_to_string(repo_fixture(&format!("base_10/base/{s}.csv"))).unwrap();
            ((*s).to_string(), csv)
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");

    er_cli::stage_ingest(
        &session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon_pairs(),
            ignore_words: &[],
            deliveries: &deliveries,
            model: &er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            run_id,
            ingested_at: "2026-01-01 00:00:00",
            scored_at: "2026-01-01 00:00:00",
            run_at: "2026-01-01 00:00:00",
        },
    )
    .unwrap();

    // One raw profile per delivered source, and nothing else: the standardized
    // corpus does not exist yet at this point in the pipeline, so profiling it
    // here would have described an empty or absent relation.
    assert_eq!(
        lake_count(&session, "profile_runs"),
        2,
        "one raw profile per delivery"
    );
    let rows = session
        .query_strings(
            "select subject, source_system, tier, ingest_batch_id \
             from lake.main.profile_runs order by source_system",
        )
        .unwrap();
    assert_eq!(
        rows,
        vec![
            vec![
                "raw".to_string(),
                "billing".to_string(),
                "1".to_string(),
                format!("{run_id}:billing"),
            ],
            vec![
                "raw".to_string(),
                "crm".to_string(),
                "1".to_string(),
                format!("{run_id}:crm"),
            ],
        ],
        "each profile names the delivery it describes, at tier 1"
    );

    // Tier 1 measures no blocking keys — that walk is behind an explicit
    // request rather than on the path of every import.
    assert_eq!(
        lake_count(&session, "candidate_keys"),
        0,
        "tier 1 measures no candidate keys"
    );

    // Standardize profiles its own output too, and that subject is the one the
    // publish-time advisories read: blocking and comparison both operate on
    // standardized columns, so a delivery's profile cannot speak to a config.
    er_cli::stage_standardize(
        &session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon_pairs(),
            ignore_words: &[],
            deliveries: &deliveries,
            model: &er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: std::path::Path::new(&tf_csv),
                model_version: "v0001",
                tf_snapshot_id: "01JWMDTFSNAP00000000000001",
            },
            run_id,
            ingested_at: "2026-01-01 00:00:00",
            scored_at: "2026-01-01 00:00:00",
            run_at: "2026-01-01 00:00:00",
        },
    )
    .unwrap();
    assert_eq!(
        lake_count_where(&session, "profile_runs", "subject = 'standardized'"),
        1,
        "the standardized corpus profiles itself after the rebuild"
    );
    // Approximate distinct counts here, unlike the delivery profile: an exact
    // `count(distinct)` is a per-column sort over the whole corpus on every
    // run, and nothing the advisories need wants it.
    assert_eq!(
        lake_count_where(
            &session,
            "column_profiles cp join lake.main.profile_runs pr on pr.id = cp.profile_run_id",
            "pr.subject = 'standardized' and cp.distinct_exact is not null"
        ),
        0,
        "the standardized auto-profile stays on the cheap path"
    );
    // ...but it does profile columns, so the auto-run is useful on its own and
    // not just a row in a ledger.
    assert!(
        lake_count(&session, "column_profiles") > 0,
        "the delivery's columns were profiled"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// Drift fires across two deliveries of the same source (P011).
///
/// The unit fixtures prove the rules decide correctly given a previous profile.
/// They cannot prove the previous profile is ever FOUND — that is the read
/// statement's job, and it is the part most likely to be wrong: it has to pick
/// the right prior run before the current one is MERGEd, and it joins two
/// snapshot-pinned relations, which no other statement in the catalog did until
/// now. So this walks the real path: ingest, ingest again with the corpus
/// changed, and read what the registry said.
///
/// It also pins the mechanism that this test DISCOVERED. Both columns the
/// second delivery changes — one emptied, one removed from the file entirely —
/// come back as P011, and **neither** as a column-set change: landing writes a
/// payload key for every column the config maps, so a raw profile's column set
/// is the config's and not the file's. A column only appears or disappears when
/// the mapping does, which is why P012 has no case here. The first draft of
/// this test asserted a P012 for the removed column and was wrong about the
/// product, not about the rule.
#[test]
fn a_second_delivery_reports_drift_against_the_first() {
    if !enabled() {
        return;
    }
    let (session, config, tmp) = open_seeded_lake("drift");

    let first = std::fs::read_to_string(repo_fixture("base_10/base/crm.csv")).unwrap();

    // The same records with `email_address` emptied on all but one row, and the
    // `persona_id` column dropped from the file entirely. Both are the shapes
    // this is for: a field arriving empty, and a column a source stops sending.
    let mut lines = first.lines();
    let header = lines.next().unwrap();
    let keep: Vec<&str> = header.split(',').filter(|c| *c != "phone").collect();
    let email_at = keep.iter().position(|c| *c == "email_address").unwrap();
    let drop_at = header.split(',').position(|c| c == "phone").unwrap();
    // `phone` is MAPPED by the test config; `persona_id` would not be, and an
    // unmapped column never reaches a profile at all.
    let mut second = String::new();
    second.push_str(&keep.join(","));
    second.push('\n');
    for (row, line) in lines.filter(|l| !l.is_empty()).enumerate() {
        let mut cells: Vec<String> = line.split(',').map(str::to_string).collect();
        cells.remove(drop_at);
        // Row 0 keeps its address, so the column is PRESENT-but-emptier rather
        // than absent — P011's case, not P012's.
        if row > 0 {
            cells[email_at] = String::new();
        }
        second.push_str(&cells.join(","));
        second.push('\n');
    }

    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let deliver = |run_id: &str, csv: &str, ts: &str| {
        let deliveries = vec![("crm".to_string(), csv.to_string())];
        er_cli::stage_ingest(
            &session,
            &config,
            &er_cli::PipelineInputs {
                mode: "full",
                rebuild_reason: None,
                segment: None,
                lexicon: &lexicon_pairs(),
                ignore_words: &[],
                deliveries: &deliveries,
                model: &er_cli::MatchModel {
                    settings_json: &model_json,
                    tf_csv_path: std::path::Path::new(&tf_csv),
                    model_version: "v0001",
                    tf_snapshot_id: "01JWMDTFSNAP00000000000001",
                },
                run_id,
                ingested_at: ts,
                scored_at: ts,
                run_at: ts,
            },
        )
        .unwrap();
    };

    deliver("01DRIFT000000000000000001", &first, "2026-01-01 00:00:00");
    // The first profile has nothing to compare against, so it must report NO
    // drift — not "everything appeared", which is the failure mode of reading
    // an absent previous profile as an empty one.
    let after_first = lake_count_where(&session, "profile_findings", "code in ('P011','P012')");
    assert_eq!(
        after_first, 0,
        "the first profile of a corpus cannot have drifted"
    );

    deliver("01DRIFT000000000000000002", &second, "2026-01-02 00:00:00");

    let found = session
        .query_strings(
            "select code, column_name from lake.main.profile_findings \
             where code in ('P011','P012') order by code, column_name",
        )
        .unwrap();
    assert_eq!(
        found,
        vec![
            vec!["P011".to_string(), "email_address".to_string()],
            vec!["P011".to_string(), "phone".to_string()],
        ],
        "both the emptied and the removed column report as a fill collapse, got {found:?}"
    );
    // ...and the column set is unchanged, because the config defines it. An
    // assertion rather than an omission: a P012 appearing here would mean the
    // raw profile had started tracking the file's columns instead, which would
    // make every optional column look like a schema change.
    assert_eq!(
        lake_count_where(&session, "profile_findings", "code = 'P012'"),
        0,
        "a raw profile's column set follows the mapping, not the delivery"
    );

    // The message has to say SINCE WHEN, or a reader cannot tell whether to
    // look at today's delivery or last quarter's.
    let message = session
        .query_strings("select message from lake.main.profile_findings where code = 'P011' limit 1")
        .unwrap();
    assert!(
        message[0][0].contains("2026-01-01"),
        "P011 must name the profile it compared against, got {:?}",
        message[0][0]
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The merge dialog's record-keyed overrides (S2.8), end to end through the
/// real lake: three personas' entities merged by an assertion star, with the
/// field pins keyed by RECORD — staged BEFORE the merge exists, landing on the
/// entity reconcile mints, resolved through the fresh membership at assemble.
///
/// base_10's personas: P1 = {crm:C001, billing:B001, webforms:W001},
/// P2 = {crm:C002, billing:B002, webforms:W003}, P3 = {crm:C003, billing:B003,
/// webforms:W004} — so starring crm:C001 to billing:B002 and webforms:W004
/// merges nine records into one entity.
#[test]
fn record_keyed_overrides_land_on_the_entity_the_merge_mints() {
    if !enabled() {
        eprintln!("skipping DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (session, config, tmp) = standardized_lake("rec_override");
    match_model(&session);
    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNRECON0000000000000000",
        "2026-01-03 00:00:00",
    )
    .unwrap();
    er_cli::run_golden(&session, &config, "2026-01-03 00:00:00").unwrap();

    // The dialog's bundle, staged as `apply_staged_action` receives it: an
    // always-star to the master, the master's protect, and the field pins
    // keyed by the master's record_key. The pins are written BEFORE reconcile
    // — the merged entity's id does not exist yet, which is the entire reason
    // the overrides are record-keyed.
    let bundle = [
        serde_json::json!({"type": "add_assertion", "a": "crm:C001", "b": "billing:B002", "kind": "always", "created_by": "test"}),
        serde_json::json!({"type": "add_assertion", "a": "crm:C001", "b": "webforms:W004", "kind": "always", "created_by": "test"}),
        serde_json::json!({"type": "protect_record", "record_key": "crm:C001", "created_by": "test"}),
        serde_json::json!({"type": "override_field_by_record", "record_key": "crm:C001", "attribute": "email", "value": "chosen@merge.test", "created_by": "test"}),
        serde_json::json!({"type": "override_field_by_record", "record_key": "crm:C001", "attribute": "addr_city", "created_by": "test"}),
        // A second pin for the same field on a DIFFERENT member, staged later:
        // latest created_at wins, which is what makes a re-opened dialog's new
        // choice beat the earlier merge's.
        serde_json::json!({"type": "override_field_by_record", "record_key": "billing:B001", "attribute": "given_name", "value": "earlier@ignored", "created_by": "test"}),
    ];
    for (i, action) in bundle.iter().enumerate() {
        er_cli::apply_staged_action(
            &session,
            &format!("01TESTACTION{i:018}"),
            action,
            "2026-01-04 00:00:00",
        )
        .unwrap();
    }
    // The later pin for the same attribute (staged after the first, so its
    // created_at is newer): the winner.
    er_cli::apply_staged_action(
        &session,
        "01TESTACTION999999999999999999",
        &serde_json::json!({"type": "override_field_by_record", "record_key": "crm:C001", "attribute": "given_name", "value": "Roberto", "created_by": "test"}),
        "2026-01-04 00:01:00",
    )
    .unwrap();

    er_cli::run_reconcile(
        &session,
        &config,
        "01RUNRECON0000000000000001",
        "2026-01-04 00:02:00",
    )
    .unwrap();
    er_cli::run_golden(&session, &config, "2026-01-04 00:02:00").unwrap();

    // One entity now holds all nine records of P1+P2+P3.
    let merged = session
        .query_strings(&format!(
            "select entity_id, count(*) from {} where record_key in \
             ('crm:C001','billing:B001','webforms:W001','crm:C002','billing:B002','webforms:W003',\
             'crm:C003','billing:B003','webforms:W004') group by entity_id",
            er_cli::ENTITY_MEMBERSHIP
        ))
        .unwrap();
    assert_eq!(
        merged.len(),
        1,
        "all nine records in one entity: {merged:?}"
    );
    assert_eq!(merged[0][1], "9");
    let entity_id = &merged[0][0];

    // The pins landed on the minted entity: email set, addr_city cleared, and
    // the later given_name pin beat the earlier one.
    let row = session
        .query_strings(&format!(
            "select email, addr_city, given_name from {} where id = '{entity_id}'",
            er_cli::GOLDEN_RECORDS
        ))
        .unwrap();
    assert_eq!(row.len(), 1);
    assert_eq!(row[0][0], "chosen@merge.test", "record-keyed set landed");
    assert_eq!(
        row[0][1], "NULL",
        "record-keyed clear nulls the field (query_strings renders NULL)"
    );
    assert_eq!(
        row[0][2], "Roberto",
        "latest created_at wins across member rows"
    );

    // A persona outside the merge is byte-untouched (the UPDATEs scoped to
    // entities the membership join names).
    let p4 = session
        .query_strings(&format!(
            "select g.email from {} g join {} m on m.entity_id = g.id where m.record_key = 'crm:C004'",
            er_cli::GOLDEN_RECORDS,
            er_cli::ENTITY_MEMBERSHIP
        ))
        .unwrap();
    assert_eq!(p4[0][0], "marcus.whitfield@example.com", "P4 is untouched");

    let _ = std::fs::remove_dir_all(&tmp);
}

/// #1429's measurement: resolve latency against a ~520k-record standardized
/// corpus. base_10 is inflated with SQL so the corpus is large but its blocking
/// keys stay realistic (each synthetic record has its own email, phone, name and
/// birth date). Ignored by default: `DEDUPE_E2E_DUCKLAKE=1 cargo test -p er-cli
/// --test main resolve_latency_at_scale -- --ignored --nocapture`.
#[test]
#[ignore = "timing measurement for #1429; run on demand"]
fn resolve_latency_at_scale() {
    if !enabled() {
        return;
    }
    let (session, config, tmp) = run_all_base("resolve_scale");
    let target: i64 = std::env::var("ER_RESOLVE_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(520_000);
    let base: i64 = session
        .query_strings("select count(*) from lake.main.int_std_records")
        .unwrap()[0][0]
        .parse()
        .unwrap();
    let copies = (target / base).max(1);
    // er-dev's corpus is about fifteen data files, with a probe's candidates
    // spread across several of them (#1429). Each insert below writes its own
    // file, and the first few each carry a copy of the probe's best match.
    let files: i64 = std::env::var("ER_RESOLVE_FILES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15)
        .max(1);
    let per_file = ((copies - 1) / files).max(1);
    for f in 0..files {
        let (lo, hi) = (1 + f * per_file, (1 + (f + 1) * per_file).min(copies));
        let planted = if f < 5 {
            format!(
                "union all
                 select s.* replace (
                     id || ':m{f}' as id,
                     record_key || ':m{f}' as record_key,
                     content_hash || ':m{f}' as content_hash
                 )
                 from lake.main.int_std_records s where s.record_key = 'crm:C001'"
            )
        } else {
            String::new()
        };
        session
            .execute_batch(&format!(
                "insert into lake.main.int_std_records
                 select s.* replace (
                     id || ':s' || i as id,
                     record_key || ':s' || i as record_key,
                     content_hash || ':s' || i as content_hash,
                     chr(97 + (i % 26)::int) || (i // 26) || given_name as given_name,
                     'x' || i || family_name as family_name,
                     lpad((i % 99991)::varchar, 5, '0') as addr_postal,
                     'syn' || i || '.' || email as email,
                     '+1555' || lpad(i::varchar, 7, '0') as phone_e164,
                     birth_date - (i % 20000)::int as birth_date
                 )
                 from lake.main.int_std_records s, range({lo}, {hi}) t(i)
                 where s.record_key not like '%:s%' and s.record_key not like '%:m%'
                 {planted}"
            ))
            .unwrap();
    }
    let corpus: i64 = session
        .query_strings("select count(*) from lake.main.int_std_records")
        .unwrap()[0][0]
        .parse()
        .unwrap();
    eprintln!("corpus: {corpus} standardized records");

    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: std::path::Path::new(&tf_csv),
        model_version: "v0001",
        tf_snapshot_id: "01JWMDTFSNAP00000000000001",
    };
    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let payload = serde_json::json!({
        "crm_id": "LIVE-1",
        "first_name": "Robert",
        "last_name": "Chen",
        "email_address": "robert.chen@example.com",
        "phone": "(628) 555-0101",
        "street_address": "1420 Judah Street Apt 5",
        "city": "San Francisco",
        "state": "CA",
        "zip": "94107",
        "dob": "1985-03-14",
        "last_modified": "2026-01-01 00:00:00",
    });
    let mut millis = Vec::new();
    // The expected answer, through the lake (the uncached path).
    let expected = {
        let r = er_cli::resolve_record(
            &session,
            &config,
            &model,
            "crm",
            &payload,
            er_cli::Dictionaries {
                lexicon: &lexicon,
                ignore_words: &[],
            },
            10,
        )
        .unwrap();
        let shape: Vec<(String, String)> = r
            .candidates
            .iter()
            .map(|c| (c.record_key.clone(), format!("{:.6}", c.match_probability)))
            .collect();
        (r.decision, shape)
    };
    // Then er-dev's shape: the lake session is gone, and a lake-free session
    // refreshes itself from the catalog and resolves from the data files.
    // er-dev's web-api pod has a 1-CPU limit, so time single-threaded
    // (ER_RESOLVE_THREADS, default 1): a multi-core laptop hides per-call CPU.
    drop(session);
    let mut memory =
        dedupe_core::Session::open_in_memory(dedupe_core::session::SessionOptions::deterministic())
            .unwrap();
    let threads = std::env::var("ER_RESOLVE_THREADS").unwrap_or_else(|_| "1".into());
    memory
        .execute_batch(&format!("SET threads = {threads}"))
        .unwrap();
    er_cli::attach_lake(
        &mut memory,
        &tmp.join("catalog.ducklake").to_string_lossy(),
        &tmp.join("data").to_string_lossy(),
        None,
    )
    .unwrap();
    let detached = er_cli::detach_corpus(&memory, &config, "bench")
        .unwrap()
        .expect("the inflated corpus is plain data files");
    memory.detach_lake().unwrap();
    let mut cache = er_cli::ResolveCache::persistent();
    cache.set_detached(Some(detached));
    for i in 0..25 {
        let start = std::time::Instant::now();
        let result = er_cli::resolve_record_cached(
            &mut cache,
            &memory,
            &config,
            &model,
            "crm",
            &payload,
            er_cli::Dictionaries {
                lexicon: &lexicon,
                ignore_words: &[],
            },
            10,
        )
        .unwrap();
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        if i >= 5 {
            millis.push(elapsed);
        }
        let shape: Vec<(String, String)> = result
            .candidates
            .iter()
            .map(|c| (c.record_key.clone(), format!("{:.6}", c.match_probability)))
            .collect();
        assert_eq!(expected, (result.decision.clone(), shape));
    }
    millis.sort_by(f64::total_cmp);
    let pct = |p: f64| millis[((millis.len() as f64 - 1.0) * p).round() as usize];
    let (decision, candidates) = expected;
    eprintln!(
        "resolve over {corpus} records: p50 {:.0} ms, p95 {:.0} ms, max {:.0} ms ({} timed calls); decision {decision}, candidates {candidates:?}",
        pct(0.50),
        pct(0.95),
        pct(1.0),
        millis.len()
    );
}

/// #1429: a resolve over the lake's data files (`detach_corpus`, for a session
/// that must not hold a DuckDB-file catalog) answers exactly as a resolve
/// through the lake: same decision, candidates, probabilities and entities.
#[test]
fn a_detached_resolve_matches_the_lake_resolve() {
    if !enabled() {
        return;
    }
    let (session, config, tmp) = run_all_base("resolve_detached");
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: std::path::Path::new(&tf_csv),
        model_version: "v0001",
        tf_snapshot_id: "01JWMDTFSNAP00000000000001",
    };
    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let payload = serde_json::json!({
        "crm_id": "LIVE-1",
        "first_name": "Robert",
        "last_name": "Chen",
        "email_address": "robert.chen@example.com",
        "phone": "(628) 555-0101",
        "street_address": "1420 Judah Street Apt 5",
        "city": "San Francisco",
        "state": "CA",
        "zip": "94107",
        "dob": "1985-03-14",
        "last_modified": "2026-01-01 00:00:00",
    });
    let dictionaries = || er_cli::Dictionaries {
        lexicon: &lexicon,
        ignore_words: &[],
    };
    let shape = |r: &er_cli::ResolveResult| {
        (
            r.decision.clone(),
            r.candidates
                .iter()
                .map(|c| {
                    (
                        c.record_key.clone(),
                        c.entity_id.clone(),
                        format!("{:.9}", c.match_probability),
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let through_lake = er_cli::resolve_record(
        &session,
        &config,
        &model,
        "crm",
        &payload,
        dictionaries(),
        10,
    )
    .unwrap();

    // The serving session refreshes itself: attach, list the corpus files and
    // copy the membership, detach. The lake session holds the file catalog's
    // lock, so it is released first, as a separate pod would be.
    drop(session);
    let mut memory =
        dedupe_core::Session::open_in_memory(dedupe_core::session::SessionOptions::deterministic())
            .unwrap();
    er_cli::attach_lake(
        &mut memory,
        &tmp.join("catalog.ducklake").to_string_lossy(),
        &tmp.join("data").to_string_lossy(),
        None,
    )
    .unwrap();
    let detached = er_cli::detach_corpus(&memory, &config, "stamp-1")
        .unwrap()
        .expect("base_10's corpus is plain data files");
    memory.detach_lake().unwrap();
    let mut cache = er_cli::ResolveCache::persistent();
    cache.set_detached(Some(detached));
    for _ in 0..2 {
        let from_files = er_cli::resolve_record_cached(
            &mut cache,
            &memory,
            &config,
            &model,
            "crm",
            &payload,
            dictionaries(),
            10,
        )
        .unwrap();
        assert_eq!(shape(&from_files), shape(&through_lake));
        assert_eq!(from_files.snapshot, through_lake.snapshot);
    }
    assert!(
        through_lake
            .candidates
            .iter()
            .any(|c| c.entity_id.is_some()),
        "the comparison covers the membership join"
    );
}

/// #1429: a session kept attached to its lake (a Postgres catalog) serves its
/// candidates from an in-memory corpus copy keyed by lake snapshot. It answers
/// as the uncached lake resolve does, and a write that makes a new snapshot
/// rebuilds the copy, so a record that lands later is a candidate at once.
#[test]
fn a_cached_attached_resolve_matches_the_lake_resolve() {
    if !enabled() {
        return;
    }
    let (session, config, _tmp) = run_all_base("resolve_attached");
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: std::path::Path::new(&tf_csv),
        model_version: "v0001",
        tf_snapshot_id: "01JWMDTFSNAP00000000000001",
    };
    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let payload = serde_json::json!({
        "crm_id": "LIVE-1",
        "first_name": "Robert",
        "last_name": "Chen",
        "email_address": "robert.chen@example.com",
        "phone": "(628) 555-0101",
        "street_address": "1420 Judah Street Apt 5",
        "city": "San Francisco",
        "state": "CA",
        "zip": "94107",
        "dob": "1985-03-14",
        "last_modified": "2026-01-01 00:00:00",
    });
    let dictionaries = || er_cli::Dictionaries {
        lexicon: &lexicon,
        ignore_words: &[],
    };
    let shape = |r: &er_cli::ResolveResult| {
        (
            r.decision.clone(),
            r.candidates
                .iter()
                .map(|c| {
                    (
                        c.record_key.clone(),
                        c.entity_id.clone(),
                        format!("{:.9}", c.match_probability),
                    )
                })
                .collect::<Vec<_>>(),
            r.snapshot,
        )
    };
    let uncached = |session: &dedupe_core::Session| {
        er_cli::resolve_record(
            session,
            &config,
            &model,
            "crm",
            &payload,
            dictionaries(),
            10,
        )
        .unwrap()
    };
    let mut cache = er_cli::ResolveCache::persistent();
    let mut cached = |session: &dedupe_core::Session| {
        er_cli::resolve_record_cached(
            &mut cache,
            session,
            &config,
            &model,
            "crm",
            &payload,
            dictionaries(),
            10,
        )
        .unwrap()
    };
    let before = uncached(&session);
    for _ in 0..2 {
        assert_eq!(shape(&cached(&session)), shape(&before));
    }

    // A new snapshot: a copy of the probe's best match lands in the lake.
    session
        .execute_batch(
            "insert into lake.main.int_std_records
             select s.* replace (
                 id || ':late' as id,
                 record_key || ':late' as record_key,
                 content_hash || ':late' as content_hash
             )
             from lake.main.int_std_records s where s.record_key = 'crm:C001'",
        )
        .unwrap();
    let after = uncached(&session);
    assert!(
        after
            .candidates
            .iter()
            .any(|c| c.record_key == "crm:C001:late"),
        "the late record is a candidate through the lake: {after:?}"
    );
    assert_eq!(shape(&cached(&session)), shape(&after));
}

/// #1429: what a warm call costs the session er-dev keeps between requests.
/// p3live is served from a detached corpus on a network filesystem, where a
/// 411 ms resolve was 227 ms standardizing the one probe record and 138 ms
/// fetching candidate rows from the data files. Read from DuckDB's own query
/// and file-system logs, a warm call:
/// - opens and reads no corpus data file, and runs no `read_parquet` at all:
///   its candidates come out of the session's in-memory corpus copy. Serving
///   the files' bytes from cache was not enough, because decoding even one row
///   decodes its whole row group, and er-dev's candidates spanned several files;
/// - extracts each payload field once while standardizing the probe (the
///   inline rendering planned `phone` 38 times);
/// - leaves the session's temp tables and views as it found them (it used to
///   add three of each, about 400 KB, per call);
///
/// and still answers exactly as a resolve through the lake.
#[test]
fn a_warm_detached_resolve_reads_no_file_and_standardizes_each_field_once() {
    if !enabled() {
        return;
    }
    let (session, config, tmp) = run_all_base("resolve_warm");
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: std::path::Path::new(&tf_csv),
        model_version: "v0001",
        tf_snapshot_id: "01JWMDTFSNAP00000000000001",
    };
    let lexicon: Vec<(String, String)> = include_str!("fixtures/nickname_variants.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let payload = serde_json::json!({
        "crm_id": "LIVE-1",
        "first_name": "Robert",
        "last_name": "Chen",
        "email_address": "robert.chen@example.com",
        "phone": "(628) 555-0101",
        "street_address": "1420 Judah Street Apt 5",
        "city": "San Francisco",
        "state": "CA",
        "zip": "94107",
        "dob": "1985-03-14",
        "last_modified": "2026-01-01 00:00:00",
    });
    let dictionaries = || er_cli::Dictionaries {
        lexicon: &lexicon,
        ignore_words: &[],
    };
    let shape = |r: &er_cli::ResolveResult| {
        (
            r.decision.clone(),
            r.candidates
                .iter()
                .map(|c| {
                    (
                        c.record_key.clone(),
                        c.entity_id.clone(),
                        format!("{:.9}", c.match_probability),
                    )
                })
                .collect::<Vec<_>>(),
            r.snapshot,
        )
    };
    let through_lake = er_cli::resolve_record(
        &session,
        &config,
        &model,
        "crm",
        &payload,
        dictionaries(),
        10,
    )
    .unwrap();
    assert!(!through_lake.candidates.is_empty(), "the probe has matches");

    drop(session);
    let mut memory =
        dedupe_core::Session::open_in_memory(dedupe_core::session::SessionOptions::deterministic())
            .unwrap();
    er_cli::attach_lake(
        &mut memory,
        &tmp.join("catalog.ducklake").to_string_lossy(),
        &tmp.join("data").to_string_lossy(),
        None,
    )
    .unwrap();
    let detached = er_cli::detach_corpus(&memory, &config, "stamp-1")
        .unwrap()
        .expect("base_10's corpus is plain data files");
    memory.detach_lake().unwrap();
    let mut cache = er_cli::ResolveCache::persistent();
    cache.set_detached(Some(detached));
    let mut resolve = |memory: &dedupe_core::Session| {
        er_cli::resolve_record_cached(
            &mut cache,
            memory,
            &config,
            &model,
            "crm",
            &payload,
            dictionaries(),
            10,
        )
        .unwrap()
    };
    // Cold, then warm: the first call builds the key and TF tables and reads
    // the candidates' files once.
    for _ in 0..2 {
        assert_eq!(shape(&resolve(&memory)), shape(&through_lake));
    }

    let temp_objects = |memory: &dedupe_core::Session| {
        memory
            .query_strings(
                "select (select count(*) from duckdb_tables() where temporary) \
                      + (select count(*) from duckdb_views() where temporary)",
            )
            .unwrap()[0][0]
            .clone()
    };
    let before = temp_objects(&memory);
    memory
        .execute_batch(
            "CALL enable_logging(['QueryLog', 'FileSystem'], level := 'trace'); \
             CALL truncate_duckdb_logs();",
        )
        .unwrap();
    let warm = resolve(&memory);
    let logged = |kind: &str| {
        memory
            .query_strings(&format!(
                "select message from duckdb_logs where type = '{kind}'"
            ))
            .unwrap()
            .into_iter()
            .map(|row| row[0].clone())
            .collect::<Vec<_>>()
    };
    let file_ops = logged("FileSystem");
    let queries = logged("QueryLog");
    memory.execute_batch("CALL disable_logging();").unwrap();
    assert_eq!(shape(&warm), shape(&through_lake));

    let data = tmp.join("data");
    let data = data.to_string_lossy();
    let corpus_io: Vec<&String> = file_ops
        .iter()
        .filter(|op| op.contains(data.as_ref()))
        .collect();
    assert!(
        corpus_io.is_empty(),
        "a warm resolve opened or read the corpus files: {corpus_io:#?}"
    );
    assert!(
        queries.iter().any(|q| q.contains("__resolve_std")),
        "the query log saw the probe's standardization"
    );
    let parquet: Vec<&String> = queries
        .iter()
        .filter(|q| q.contains("read_parquet"))
        .collect();
    assert!(
        parquet.is_empty(),
        "a warm resolve decoded Parquet: {parquet:#?}"
    );
    for column in config.sources["crm"].columns.values() {
        let extract = format!("json_extract_string(payload, '{column}')");
        let copies: usize = queries.iter().map(|q| q.matches(&extract).count()).sum();
        assert_eq!(copies, 1, "{extract} was planned {copies} times");
    }
    assert_eq!(
        temp_objects(&memory),
        before,
        "the call left temp tables or views behind"
    );
}
