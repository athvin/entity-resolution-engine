//! Account entity-type end-to-end gate (behind `DEDUPE_E2E_DUCKLAKE=1`, like the
//! person `lake_e2e`): `run_all` over a tiny Account corpus with the committed
//! hand-authored `acct_model_v1`, asserting the Account matching + golden
//! assembly produce the expected entities. The person pipeline is untouched
//! (separate fixtures/model, and every pipeline branch is gated on
//! `entity_type == account`). Correctness is asserted behaviourally: records that
//! are the same company co-cluster, distinct companies do not, and
//! `acct_golden_records` assembles one row per entity.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use er_config::load_config_str;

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

#[test]
fn acct_run_all_clusters_accounts_and_assembles_golden() {
    if !enabled() {
        eprintln!("skipping Account DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("er_cli_acct_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let session = er_cli::open_lake(&catalog, &data_path).unwrap();
    let config =
        load_config_str(&std::fs::read_to_string(repo_fixture("acct_base/config.yaml")).unwrap())
            .unwrap();
    assert!(
        !config.entity_type.is_person(),
        "fixture is an account config"
    );

    let deliveries: Vec<(String, String)> = ["crm", "vendors"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("acct_base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("acct_model_v1.json")).unwrap();
    let tf_csv = repo_fixture("acct_model_v1.tf.csv");
    let lexicon: Vec<(String, String)> = Vec::new(); // accounts use no nickname lexicon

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
                tf_csv_path: Path::new(&tf_csv),
                model_version: "acct_v1",
                tf_snapshot_id: "ACCTTFSNAP0000000000000001",
            },
            run_id: "01ACCTRUNALL0000000000000000",
            ingested_at: "2026-03-01 00:00:00",
            scored_at: "2026-03-02 00:00:00",
            run_at: "2026-03-03 00:00:00",
        },
    )
    .unwrap();

    // Membership: 7 account records → 4 entities (3 merged dup pairs + 1 singleton),
    // written to the SHARED entity-agnostic tables.
    let rows: Vec<(String, String)> = session
        .query_strings(
            "select record_key, entity_id from lake.main.entity_membership order by record_key",
        )
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    assert_eq!(rows.len(), 7, "7 account records land in membership");
    let by_rk: BTreeMap<String, String> =
        rows.iter().map(|(rk, e)| (rk.clone(), e.clone())).collect();
    let entities: BTreeSet<String> = rows.iter().map(|(_, e)| e.clone()).collect();
    assert_eq!(
        entities.len(),
        4,
        "4 account entities (Acme/Globex/Initech merged, Umbrella alone)"
    );

    // The three same-company pairs (different sources, name-suffix/domain/phone
    // variations) must co-cluster.
    for (a, b) in [
        ("crm:c1", "vendors:v1"),
        ("crm:c2", "vendors:v2"),
        ("crm:c3", "vendors:v3"),
    ] {
        assert_eq!(
            by_rk.get(a),
            by_rk.get(b),
            "{a} and {b} are the same company and must co-cluster"
        );
    }
    // Umbrella (distinct company) must stay separate + be a singleton.
    assert_ne!(
        by_rk.get("crm:c4"),
        by_rk.get("crm:c1"),
        "Umbrella must not merge with Acme"
    );
    let umbrella = by_rk.get("crm:c4").unwrap();
    assert_eq!(
        rows.iter().filter(|(_, e)| e == umbrella).count(),
        1,
        "Umbrella is a singleton entity"
    );

    // Golden: one assembled row per entity, each with a surviving company_name +
    // domain (proves acct_golden_lineage/acct_golden_records assembled).
    let golden: Vec<(String, String)> = session
        .query_strings(
            "select coalesce(company_name, ''), coalesce(domain, '') \
             from lake.main.acct_golden_records order by id",
        )
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    assert_eq!(golden.len(), 4, "one golden row per account entity");
    assert!(
        golden.iter().all(|(c, d)| !c.is_empty() && !d.is_empty()),
        "every account golden row has a surviving company_name and domain"
    );

    let before_records = session
        .query_strings("select * from lake.main.acct_golden_records order by id")
        .unwrap();
    let before_lineage = session
        .query_strings("select * from lake.main.acct_golden_lineage order by all")
        .unwrap();
    let checks = std::cell::Cell::new(0);
    let failed = er_cli::golden_task::run_account_guarded(
        session.connection(),
        &config,
        "2026-04-01 00:00:00",
        Some(r#"{"remote_attempt":"fenced-attempt"}"#),
        || {
            checks.set(checks.get() + 1);
            anyhow::ensure!(
                checks.get() == 1,
                "attempt lost ownership before publication"
            );
            Ok(())
        },
    );
    assert!(failed.is_err());
    assert_eq!(
        checks.get(),
        2,
        "failure occurs after the new tables were staged"
    );
    assert_eq!(
        session
            .query_strings("select * from lake.main.acct_golden_records order by id")
            .unwrap(),
        before_records
    );
    assert_eq!(
        session
            .query_strings("select * from lake.main.acct_golden_lineage order by all")
            .unwrap(),
        before_lineage
    );
    let receipts = |attempt: &str| {
        session
            .query_strings(&format!(
                "select count(*) from ducklake_snapshots('lake') \
                 where commit_extra_info = '{{\"remote_attempt\":\"{attempt}\"}}'"
            ))
            .unwrap()[0][0]
            .clone()
    };
    // A rolled-back publication leaves no receipt: absence is evidence.
    assert_eq!(receipts("fenced-attempt"), "0");
    er_cli::golden_task::run_account_guarded(
        session.connection(),
        &config,
        // The baseline's logical time, so the stable comparison below holds.
        "2026-03-03 00:00:00",
        Some(r#"{"remote_attempt":"published-attempt"}"#),
        || Ok(()),
    )
    .unwrap();
    // The receipt is atomic with the commit that published both tables.
    assert_eq!(receipts("published-attempt"), "1");
    // assembled_at is explicitly volatile in the entity contract. Rollback
    // above preserves it; a successful new assembly gets a fresh wall clock.
    let stable_records = session
        .query_strings(
            "select * exclude(assembled_at) from lake.main.acct_golden_records order by id",
        )
        .unwrap();
    er_cli::run_golden(&session, &config, "2026-03-03 00:00:00").unwrap();
    assert_eq!(
        session
            .query_strings(
                "select * exclude(assembled_at) from lake.main.acct_golden_records order by id"
            )
            .unwrap(),
        stable_records
    );
    assert_eq!(
        session
            .query_strings("select * from lake.main.acct_golden_lineage order by all")
            .unwrap(),
        before_lineage
    );

    // #664: `doctor` over this healthy account lake reports ok and names the
    // account relations, not three false person absences.
    let report = er_cli::doctor(&session, &config).unwrap();
    assert_eq!(report["ok"], true, "a healthy account lake is ok: {report}");
    let relations = report["relations"].as_array().unwrap();
    for name in [
        "acct_int_std_records",
        "acct_golden_records",
        "acct_golden_lineage",
    ] {
        let rel = relations
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("doctor lists {name}: {report}"));
        assert_eq!(rel["present"], true, "{name} present: {report}");
        assert!(
            rel["rows"].as_u64().unwrap() > 0,
            "{name} has rows: {report}"
        );
    }
    for name in ["int_std_records", "golden_records", "golden_lineage"] {
        assert!(
            relations.iter().all(|r| r["name"] != name),
            "an account lake is not probed for the person relation {name}: {report}"
        );
    }

    // #529: online resolve works on an account dataset — the probe is
    // standardized as an account and scored against acct_int_std_records. A
    // re-keyed copy of Acme lands in Acme's entity; a stranger matches nothing.
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: Path::new(&tf_csv),
        model_version: "acct_v1",
        tf_snapshot_id: "ACCTTFSNAP0000000000000001",
    };
    let acme = serde_json::json!({
        "crm_id": "c-new", "company": "ACME, Inc", "website": "acme.com",
        "phone": "415.555.0100", "street": "1 Main St", "city": "Springfield",
        "state": "CA", "zip": "90001", "last_modified": "2026-03-04"
    });
    let hit = er_cli::resolve_record(
        &session,
        &config,
        &model,
        "crm",
        &acme,
        er_cli::Dictionaries::default(),
        10,
    )
    .unwrap();
    let best = hit
        .candidates
        .first()
        .unwrap_or_else(|| panic!("Acme resolves: {hit:?}"));
    assert_eq!(
        best.entity_id.as_deref(),
        by_rk.get("crm:c1").map(String::as_str),
        "{hit:?}"
    );
    assert_ne!(hit.decision, "reject", "{hit:?}");
    let stranger = serde_json::json!({
        "crm_id": "c-x", "company": "Zyxwv Holdings", "website": "zyxwv.example",
        "phone": "212-555-9999", "street": "77 Nowhere Ln", "city": "Lakeview",
        "state": "WA", "zip": "98001", "last_modified": "2026-03-04"
    });
    let miss = er_cli::resolve_record(
        &session,
        &config,
        &model,
        "crm",
        &stranger,
        er_cli::Dictionaries::default(),
        10,
    )
    .unwrap();
    assert_eq!(miss.decision, "reject", "{miss:?}");

    let _ = std::fs::remove_dir_all(&tmp);
}

/// Partition from `entity_id -> member` rows: the set of clusters, insensitive
/// to the entity ids themselves.
fn partition(pairs: &[(String, String)]) -> BTreeSet<BTreeSet<String>> {
    let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (entity, member) in pairs {
        by.entry(entity.clone()).or_default().insert(member.clone());
    }
    by.into_values().collect()
}

/// A hand-authored scenario's declared ground truth, as a partition over
/// `record_key`s. `truth.csv` is read only by tests — the pipeline never sees
/// it — and it is what makes a cluster-count grid mean anything: without it the
/// grid can only report that the number moved, not which direction is wrong.
fn truth_partition(scenario: &str) -> BTreeSet<BTreeSet<String>> {
    let csv = std::fs::read_to_string(repo_fixture(&format!("{scenario}/truth.csv"))).unwrap();
    let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in csv.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        assert_eq!(
            f.len(),
            3,
            "truth.csv row is persona,source,record_id: {line}"
        );
        by.entry(f[0].to_string())
            .or_default()
            .insert(format!("{}:{}", f[1], f[2]));
    }
    by.into_values().collect()
}

/// What one resolve of `acct_10` produced: the entity partition, and the
/// per-pair `evidence` of every scored pair. The evidence is kept because the
/// central finding here is about two pairs whose evidence is *identical*, and a
/// cluster count alone cannot show that.
struct Resolved {
    clusters: BTreeSet<BTreeSet<String>>,
    evidence: BTreeMap<(String, String), String>,
}

impl Resolved {
    fn of(&self, a: &str, b: &str) -> &str {
        self.evidence
            .get(&(a.to_string(), b.to_string()))
            .map_or_else(|| panic!("no scored pair {a} <-> {b}"), String::as_str)
    }
}

/// Resolve `acct_10` with `cfg` compiled at `bits` (and optionally an overridden
/// `auto_merge`).
fn resolve_acct_10(tag: &str, bits: f64, cfg: &str, auto_merge: Option<f64>) -> Resolved {
    resolve_scenario("acct_10", tag, bits, cfg, auto_merge)
}

/// Resolve any three-source account scenario (`crm`, `vendors`, `billing`
/// under `<scenario>/base/`) with `cfg` compiled at `bits`.
fn resolve_scenario(
    scenario: &str,
    tag: &str,
    bits: f64,
    cfg: &str,
    auto_merge: Option<f64>,
) -> Resolved {
    let tmp = std::env::temp_dir().join(format!(
        "er_cli_acctscale_{scenario}_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let session = er_cli::open_lake(&catalog, &data_path).unwrap();

    let mut config = load_config_str(&std::fs::read_to_string(repo_fixture(cfg)).unwrap()).unwrap();
    config.thresholds.full_agreement_bits = Some(bits);
    if let Some(am) = auto_merge {
        config.thresholds.auto_merge = am;
    }
    let compiled = er_compile::compile(&config).expect("the account config compiles at this scale");

    let deliveries: Vec<(String, String)> = ["crm", "vendors", "billing"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("{scenario}/base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let tf_csv = repo_fixture("acct_model_v1.tf.csv");
    let lexicon: Vec<(String, String)> = Vec::new();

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
                tf_csv_path: Path::new(&tf_csv),
                model_version: "acct_grid",
                tf_snapshot_id: "ACCTTFSNAP0000000000000001",
            },
            run_id: "01ACCTGRID000000000000000000",
            ingested_at: "2026-03-01 00:00:00",
            scored_at: "2026-03-02 00:00:00",
            run_at: "2026-03-03 00:00:00",
        },
    )
    .unwrap();

    let rows: Vec<(String, String)> = session
        .query_strings(
            "select entity_id, record_key from lake.main.entity_membership order by record_key",
        )
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let evidence: BTreeMap<(String, String), String> = session
        .query_strings(
            "select rec_a_key, rec_b_key, coalesce(evidence,'') \
             from lake.main.match_scores order by rec_a_key, rec_b_key",
        )
        .unwrap()
        .into_iter()
        .map(|r| ((r[0].clone(), r[1].clone()), r[2].clone()))
        .collect();
    let out = Resolved {
        clusters: partition(&rows),
        evidence,
    };
    drop(session);
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

const BASE_CFG: &str = "acct_10/config.yaml";
const JW_CFG: &str = "acct_10/config_domain_jw.yaml";
/// The scenario config plus the `variant_match` level (#662).
const VARIANT_CFG: &str = "acct_10/config_variant.yaml";

/// Hooli and Vandelay are two distinct companies that share a switchboard
/// number and a coworking address — the `shared_switchboard` trap.
const HOOLI: [&str; 2] = ["crm:c8", "vendors:v8"];
const VANDELAY: [&str; 2] = ["billing:b9", "crm:c9"];

/// **The finding.** At the shipped `DEFAULT_FULL_AGREEMENT_BITS` the compiled
/// account model fuses Hooli Systems and Vandelay Industries into one account.
///
/// This is the concrete cost of the measurement in
/// `er-compile/tests/score_scale_calibration.rs`: the committed person model
/// measures ~60 bits of full agreement, the committed account model ~21.8, and
/// `compile` hands both the same 60. Scoring an account corpus ~2.7x louder than
/// its own reference model supports is not a safe direction — it buys recall with
/// false merges, which the constant's own doc comment calls the more expensive
/// mistake. Here it is, costing one.
#[test]
fn the_shipped_score_scale_merges_two_distinct_accounts() {
    if !enabled() {
        eprintln!("skipping Account scale (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let truth = truth_partition("acct_10");
    assert_eq!(
        truth.len(),
        10,
        "acct_10 declares 10 accounts over 20 records"
    );

    let default_bits = er_compile::CompileOptions::default().full_agreement_bits;
    let got = resolve_acct_10("default", default_bits, BASE_CFG, None);

    let fused: BTreeSet<String> = HOOLI
        .iter()
        .chain(VANDELAY.iter())
        .map(|s| (*s).to_string())
        .collect();
    assert!(
        got.clusters.contains(&fused),
        "expected the shipped scale to fuse Hooli with Vandelay; got {:?}",
        got.clusters
    );
    assert_ne!(
        got.clusters, truth,
        "if this now equals truth the scale has been recalibrated — update the finding, do not delete it"
    );
}

/// Why the scale alone cannot be fixed: the false merge above and a **true**
/// duplicate carry byte-identical evidence.
///
/// `billing:b4` (ITCH Systems, `intiech.io`) is the same company as
/// `crm:c4`/`vendors:v4` (Initech, `initech.io`) — a d/b/a alias on a
/// transposed domain. Against the four comparisons this model has, that pair and
/// the Hooli/Vandelay pair agree on exactly the same fields (postal and phone)
/// and disagree on exactly the same fields (name and domain). Same gamma vector,
/// same per-field weights, same total.
///
/// So **no value of `full_agreement_bits` and no `auto_merge` threshold can
/// accept one and reject the other.** Any monotone rescaling moves both together.
/// This is why the account gap was never a matter of picking a better constant.
#[test]
fn a_true_duplicate_and_a_false_merge_are_indistinguishable_to_this_model() {
    if !enabled() {
        eprintln!("skipping Account scale (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let got = resolve_acct_10("identical", 44.0, BASE_CFG, None);
    let true_dup = got.of("billing:b4", "crm:c4");
    let false_pair = got.of("crm:c8", "crm:c9");
    assert_eq!(
        true_dup, false_pair,
        "a true duplicate and a false pair must be shown to carry the SAME evidence; \
         if they now differ, the comparison space gained a discriminating feature"
    );
    assert!(
        true_dup.contains("\"gamma_domain_norm\":0"),
        "both score domain as a plain disagreement — the model has no near-match \
         level on domain, which is the missing feature: {true_dup}"
    );
}

/// The remedy, measured: a near-match level on `domain_norm` plus a scale and a
/// threshold that fit the account model resolve `acct_10` exactly.
///
/// `intiech.io` vs `initech.io` is one transposition; `hooli.com` vs
/// `vandelay.com` is unrelated. A `jaro_winkler` level separates them —
/// 12.0 bits against 4.3 — where `exact | else` cannot. The level alone is not
/// enough, because at `auto_merge: 0.95` *both* still clear the bar; and the
/// threshold alone is not enough, because at 60 bits the false pair's
/// probability exceeds even 0.995. All three have to move together, which is
/// the actual answer to "what should the account scale be".
#[test]
fn the_account_corpus_resolves_exactly_at_a_measured_scale_and_threshold() {
    if !enabled() {
        eprintln!("skipping Account scale (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let truth = truth_partition("acct_10");

    let fitted = resolve_acct_10(
        "fitted",
        er_compile::ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS,
        JW_CFG,
        Some(0.99),
    );
    assert_eq!(
        fitted.clusters, truth,
        "44 bits + a domain near-match level + auto_merge 0.99 must resolve acct_10 exactly"
    );

    // The scale is load-bearing independently of the threshold: at the shipped
    // 60 bits the false pair clears even a 0.995 auto_merge.
    let default_bits = er_compile::CompileOptions::default().full_agreement_bits;
    let loud = resolve_acct_10("loud_strict", default_bits, JW_CFG, Some(0.995));
    assert_ne!(
        loud.clusters, truth,
        "a stricter threshold alone must NOT be able to rescue the shipped scale"
    );
}

/// The #662 repro, kept green: an account config declaring `variant_match`
/// compiles to the `company_variants` column and the pipeline RUNS — before
/// the fix it died at predict with `Binder Error: ... "name_variants"`.
///
/// `company_variants` is the one-element list of `company_name_norm`, so the
/// level can never fire where `exact` did not already; its value here is that
/// the declared token is no longer fatal, scored with the weight the model
/// assigns it. The config is the measured answer (`config_domain_jw.yaml`)
/// plus the level, and the corpus still resolves exactly at the measured
/// scale — the level redistributes `company_name_norm`'s bits, so this is
/// also the guard against that redistribution quietly costing a persona.
#[test]
fn variant_match_runs_on_an_account_config() {
    if !enabled() {
        eprintln!("skipping Account variant_match (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    // The compiled model carries the level over the ACCOUNT column — the byte
    // string the hand-authored `acct_model_v1.json` pins (quotes escaped: the
    // model is serialized JSON text).
    let cfg = std::fs::read_to_string(repo_fixture(VARIANT_CFG)).unwrap();
    let config = load_config_str(&cfg).unwrap();
    let compiled =
        er_compile::compile(&config).expect("an account config declaring variant_match compiles");
    assert!(
        compiled
            .model_json
            .contains("list_intersect(\\\"company_variants_l\\\", \\\"company_variants_r\\\")"),
        "the level resolves to the account variants column"
    );
    assert!(
        !compiled.model_json.contains("name_variants"),
        "no person column leaks into an account model"
    );

    // And the run that used to die resolves the corpus exactly.
    let got = resolve_acct_10("variant", 44.0, VARIANT_CFG, Some(0.99));
    let truth = truth_partition("acct_10");
    assert_eq!(
        got.clusters, truth,
        "variant_match declared and runnable: acct_10 resolves to truth at the measured scale"
    );
}

/// Resolve the two-record "Acme Pty" vs "Acme" corpus with `ignore_words`
/// seeded as given, returning the standardized `(record_key,
/// company_name_norm)` rows and the entity partition.
fn resolve_ignore_words_pair(
    tag: &str,
    ignore_words: &[(String, String)],
) -> (Vec<(String, String)>, BTreeSet<BTreeSet<String>>) {
    let tmp = std::env::temp_dir().join(format!("er_cli_acctiw_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let session = er_cli::open_lake(&catalog, &data_path).unwrap();

    let mut config =
        load_config_str(&std::fs::read_to_string(repo_fixture("acct_base/config.yaml")).unwrap())
            .unwrap();
    config.transforms.insert(
        "company_name".to_string(),
        vec![er_config::TransformRule::IgnoreWords {
            dictionary: "legal_suffixes".to_string(),
        }],
    );

    // Identical but for the one suffix token: `domain_exact` blocks the pair
    // together either way, and every other compared field agrees, so
    // `company_name` — the account config's only comparison — decides.
    let csv = "crm_id,company,website,phone,street,city,state,zip,last_modified\n\
               a1,Acme Pty,acme.com,+14155550100,1 Main St,Springfield,IL,62701,2026-01-01\n\
               a2,Acme,acme.com,+14155550100,1 Main St,Springfield,IL,62701,2026-01-01\n";
    let deliveries = vec![("crm".to_string(), csv.to_string())];
    let model_json = std::fs::read_to_string(repo_fixture("acct_model_v1.json")).unwrap();
    let tf_csv = repo_fixture("acct_model_v1.tf.csv");
    let lexicon: Vec<(String, String)> = Vec::new();

    er_cli::run_all(
        &session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &lexicon,
            ignore_words,
            deliveries: &deliveries,
            model: &er_cli::MatchModel {
                settings_json: &model_json,
                tf_csv_path: Path::new(&tf_csv),
                model_version: "acct_v1",
                tf_snapshot_id: "ACCTTFSNAP0000000000000001",
            },
            run_id: "01ACCTIGWL000000000000000A",
            ingested_at: "2026-03-01 00:00:00",
            scored_at: "2026-03-02 00:00:00",
            run_at: "2026-03-03 00:00:00",
        },
    )
    .unwrap();

    let norms: Vec<(String, String)> = session
        .query_strings(
            "select record_key, coalesce(company_name_norm, '') \
             from lake.main.acct_int_std_records order by record_key",
        )
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let rows: Vec<(String, String)> = session
        .query_strings(
            "select entity_id, record_key from lake.main.entity_membership order by record_key",
        )
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let clusters = partition(&rows);
    drop(session);
    let _ = std::fs::remove_dir_all(&tmp);
    (norms, clusters)
}

/// #799 golden: an ignore-words dictionary reaches Account comparison. The
/// hard-coded `company_name_norm` suffix list (inc/llc/gmbh/…) already makes
/// the ticket's literal `Acme Inc` / `Acme LLC` pair agree, so the
/// dictionary's visible work has to come from a suffix OUTSIDE that list —
/// here `pty`. "Acme Pty" vs "Acme" standardize to the same
/// `company_name_norm` only when the seeded dictionary carries the token, and
/// because the account comparison set is `company_name: [exact, null]` alone,
/// the transform is the difference between an exact agreement and a
/// disagreement on the one compared field — the pair co-clusters exactly when
/// the dictionary is loaded.
#[test]
fn ignore_words_dictionary_decides_an_account_pair() {
    if !enabled() {
        eprintln!("skipping Account ignore-words e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let (norms_with, clusters_with) =
        resolve_ignore_words_pair("with", &[("pty".to_string(), "legal_suffixes".to_string())]);
    let (norms_without, clusters_without) = resolve_ignore_words_pair("without", &[]);

    assert_eq!(
        norms_with,
        vec![
            ("crm:a1".to_string(), "acme".to_string()),
            ("crm:a2".to_string(), "acme".to_string()),
        ],
        "with `pty` in legal_suffixes, both records normalize to `acme`"
    );
    assert_eq!(
        norms_without,
        vec![
            ("crm:a1".to_string(), "acme pty".to_string()),
            ("crm:a2".to_string(), "acme".to_string()),
        ],
        "without the dictionary `pty` survives — it is outside company_name_norm's \
         hard-coded suffix list"
    );
    assert_eq!(
        clusters_with.len(),
        1,
        "dictionary loaded: the pair agrees and merges into one entity"
    );
    assert_eq!(
        clusters_without.len(),
        2,
        "dictionary absent: the sole compared field disagrees and the pair stays split"
    );
}

/// The second account corpus (#663): `acct_16`, 27 records resolving to 16
/// accounts with its own ten traps. It bounds the account scale from above,
/// where `acct_10` bounds it from below.
const JW16_CFG: &str = "acct_16/config_domain_jw.yaml";
/// Adatum and Lucerne Publishing: two companies, two records each, sharing a
/// switchboard number and a suite.
const ADATUM: [&str; 2] = ["crm:c6", "vendors:v6"];
const LUCERNE: [&str; 2] = ["crm:c7", "vendors:v7"];

/// At the account default, with the recommended account config (a near-match
/// level on `domain_norm`, `auto_merge: 0.99`), `acct_16` resolves to its
/// truth except for the one pair designed to be marginal — Proseware Inc vs
/// Prose Ware, on different domains with one phone missing, which stays apart
/// at every scale (a reviewer's call, not an auto-merge). And the shared
/// switchboard does not fuse.
#[test]
fn the_second_account_corpus_resolves_at_the_account_default() {
    if !enabled() {
        eprintln!("skipping Account scale (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let truth = truth_partition("acct_16");
    assert_eq!(
        truth.len(),
        16,
        "acct_16 declares 16 accounts over 27 records"
    );
    let gray: BTreeSet<String> = ["crm:c12", "vendors:v12"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let mut expected: BTreeSet<BTreeSet<String>> =
        truth.iter().filter(|c| **c != gray).cloned().collect();
    expected.insert(BTreeSet::from(["crm:c12".to_string()]));
    expected.insert(BTreeSet::from(["vendors:v12".to_string()]));

    let got = resolve_scenario(
        "acct_16",
        "default",
        er_compile::ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS,
        JW16_CFG,
        Some(0.99),
    );
    assert_eq!(got.clusters, expected, "acct_16 at the account default");
}

/// The window's upper bound: past it, `acct_16`'s shared switchboard fuses two
/// distinct companies even with the near-match level and a 0.99 threshold. So
/// the account default cannot simply be raised to buy recall.
#[test]
fn the_account_scale_is_bounded_above_by_the_shared_switchboard() {
    if !enabled() {
        eprintln!("skipping Account scale (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let fused: BTreeSet<String> = ADATUM
        .iter()
        .chain(LUCERNE.iter())
        .map(|s| (*s).to_string())
        .collect();
    let loud = resolve_scenario("acct_16", "loud", 52.0, JW16_CFG, Some(0.99));
    assert!(
        loud.clusters.contains(&fused),
        "at 52 bits the switchboard pair fuses: {:?}",
        loud.clusters
    );
    let at_default = resolve_scenario(
        "acct_16",
        "bound",
        er_compile::ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS,
        JW16_CFG,
        Some(0.99),
    );
    assert!(
        !at_default.clusters.contains(&fused),
        "the default stays below the bound"
    );
}

/// #1368: the match preview and the blocking estimate read the ACCOUNT corpus
/// (`acct_int_std_records`) of an account lake. Both registered
/// `int_std_records` unconditionally, so an account dataset got a 409 from each.
#[test]
fn acct_match_preview_and_blocking_estimate_read_the_account_corpus() {
    if !enabled() {
        eprintln!("skipping Account DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("er_cli_acct_preview_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let session = er_cli::open_lake(
        &tmp.join("catalog.ducklake").to_string_lossy(),
        &tmp.join("data").to_string_lossy(),
    )
    .unwrap();
    let config =
        load_config_str(&std::fs::read_to_string(repo_fixture("acct_base/config.yaml")).unwrap())
            .unwrap();
    let deliveries: Vec<(String, String)> = ["crm", "vendors"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("acct_base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("acct_model_v1.json")).unwrap();
    let tf_csv = repo_fixture("acct_model_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: Path::new(&tf_csv),
        model_version: "acct_v1",
        tf_snapshot_id: "ACCTTFSNAP0000000000000001",
    };
    er_cli::run_all(
        &session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &[],
            ignore_words: &[],
            deliveries: &deliveries,
            model: &model,
            run_id: "01ACCTPREVIEW000000000000000",
            ingested_at: "2026-03-01 00:00:00",
            scored_at: "2026-03-02 00:00:00",
            run_at: "2026-03-03 00:00:00",
        },
    )
    .unwrap();
    assert_eq!(er_cli::std_corpus(&config), "acct_int_std_records");

    // The blocking estimate counts pairs over the account corpus.
    let rules: Vec<String> = serde_json::from_str::<serde_json::Value>(&model_json).unwrap()
        ["blocking_rules_to_generate_predictions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| {
            r.as_str()
                .map(str::to_string)
                .or_else(|| r["blocking_rule"].as_str().map(str::to_string))
        })
        .collect();
    assert_ne!(rules.len(), 0, "the account model declares blocking rules");
    let estimate = er_cli::estimate_blocking(&session, &config, &model_json, &rules, 3).unwrap();
    // 7 account records: 21 possible pairs, and blocking keeps a strict subset.
    assert_eq!(estimate.total_possible_pairs, 21, "{estimate:?}");
    assert!(
        estimate.candidate_pairs > 0 && estimate.candidate_pairs < estimate.total_possible_pairs,
        "{estimate:?}"
    );

    // The match preview scores the account corpus, read-only.
    let before = session.latest_snapshot_version().unwrap();
    let preview = er_cli::preview_match(&session, &config, &model, 0.60, 0.95, 10).unwrap();
    assert!(
        preview.total > 0,
        "the account pairs are scored: {}",
        preview.total
    );
    assert!(
        preview.would_auto_merge > 0,
        "the duplicate companies would merge: {} of {}",
        preview.would_auto_merge,
        preview.total
    );
    assert_eq!(
        session.latest_snapshot_version().unwrap(),
        before,
        "a preview commits nothing"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// #1370: steward golden overrides apply on an ACCOUNT lake. The account golden
/// path returned early into `golden_task::run_account`, which never read
/// `golden_overrides` or `golden_record_overrides`, so a mass update or a merge
/// dialog choice on an account dataset was silently dropped. Both kinds are
/// applied by the correction pass and survive a later full run.
#[test]
fn acct_golden_overrides_survive_correction_and_a_full_run() {
    if !enabled() {
        eprintln!("skipping Account DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("er_cli_acct_override_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let session = er_cli::open_lake(
        &tmp.join("catalog.ducklake").to_string_lossy(),
        &tmp.join("data").to_string_lossy(),
    )
    .unwrap();
    let config =
        load_config_str(&std::fs::read_to_string(repo_fixture("acct_base/config.yaml")).unwrap())
            .unwrap();
    let deliveries: Vec<(String, String)> = ["crm", "vendors"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("acct_base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("acct_model_v1.json")).unwrap();
    let tf_csv = repo_fixture("acct_model_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: Path::new(&tf_csv),
        model_version: "acct_v1",
        tf_snapshot_id: "ACCTTFSNAP0000000000000001",
    };
    let full_run = |run_id: &str, at: &str| {
        er_cli::run_all(
            &session,
            &config,
            &er_cli::PipelineInputs {
                mode: "full",
                rebuild_reason: None,
                segment: None,
                lexicon: &[],
                ignore_words: &[],
                deliveries: &deliveries,
                model: &model,
                run_id,
                ingested_at: at,
                scored_at: at,
                run_at: at,
            },
        )
        .unwrap();
    };
    full_run("01ACCTOVERRIDE00000000000001", "2026-03-01 00:00:00");

    // Two entities: one to mass-update, one to pin through a member record.
    let rows = session
        .query_strings(
            "select g.id, min(m.record_key) from lake.main.acct_golden_records g \
             join lake.main.entity_membership m on m.entity_id = g.id \
             group by g.id order by g.id",
        )
        .unwrap();
    assert!(rows.len() >= 2, "{rows:?}");
    let (mass_entity, pinned_entity, pinned_record) =
        (rows[0][0].clone(), rows[1][0].clone(), rows[1][1].clone());
    let golden = |id: &str| {
        session
            .query_strings(&format!(
                "select coalesce(company_name, '<null>'), coalesce(domain, '<null>') \
                 from lake.main.acct_golden_records where id = '{id}'"
            ))
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
    };

    er_cli::apply_staged_action(
        &session,
        "act-acct-mass",
        &serde_json::json!({
            "type": "override_field", "entity_id": mass_entity,
            "attribute": "company_name", "value": "Steward Chosen Co",
            "created_by": "steward",
        }),
        "2026-03-02 00:00:00",
    )
    .unwrap();
    er_cli::apply_staged_action(
        &session,
        "act-acct-clear",
        &serde_json::json!({
            "type": "clear_field", "entity_id": mass_entity,
            "attribute": "domain", "created_by": "steward",
        }),
        "2026-03-02 00:00:01",
    )
    .unwrap();
    er_cli::apply_staged_action(
        &session,
        "act-acct-record",
        &serde_json::json!({
            "type": "override_field_by_record", "record_key": pinned_record,
            "attribute": "domain", "value": "dialog-choice.example",
            "created_by": "steward",
        }),
        "2026-03-02 00:00:02",
    )
    .unwrap();

    // The correction pass re-assembles golden over the staged overrides.
    er_cli::run_correct(
        &session,
        &config,
        "01ACCTOVERRIDECORRECT0000001",
        "2026-03-03 00:00:00",
    )
    .unwrap();
    assert_eq!(golden(&mass_entity), ["Steward Chosen Co", "<null>"]);
    assert_eq!(golden(&pinned_entity)[1], "dialog-choice.example");

    // And they survive a full rebuild.
    full_run("01ACCTOVERRIDE00000000000002", "2026-03-04 00:00:00");
    assert_eq!(golden(&mass_entity), ["Steward Chosen Co", "<null>"]);
    assert_eq!(golden(&pinned_entity)[1], "dialog-choice.example");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// #1372: the account arms of incremental match, the correction pass and `er
/// profile` (`account: true`), none of which a test exercised. A full run lands
/// the crm delivery; vendors then arrives as a new batch, which
/// `run_match_incremental` scores as the delta against the account corpus.
#[test]
fn acct_incremental_match_correction_and_profile_run_on_the_account_lake() {
    if !enabled() {
        eprintln!("skipping Account DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("er_cli_acct_incr_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let session = er_cli::open_lake(
        &tmp.join("catalog.ducklake").to_string_lossy(),
        &tmp.join("data").to_string_lossy(),
    )
    .unwrap();
    let config =
        load_config_str(&std::fs::read_to_string(repo_fixture("acct_base/config.yaml")).unwrap())
            .unwrap();
    let read =
        |s: &str| std::fs::read_to_string(repo_fixture(&format!("acct_base/{s}.csv"))).unwrap();
    let model_json = std::fs::read_to_string(repo_fixture("acct_model_v1.json")).unwrap();
    let tf_csv = repo_fixture("acct_model_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: Path::new(&tf_csv),
        model_version: "acct_v1",
        tf_snapshot_id: "ACCTTFSNAP0000000000000001",
    };
    er_cli::run_all(
        &session,
        &config,
        &er_cli::PipelineInputs {
            mode: "full",
            rebuild_reason: None,
            segment: None,
            lexicon: &[],
            ignore_words: &[],
            deliveries: &[("crm".to_string(), read("crm"))],
            model: &model,
            run_id: "01ACCTINCRBASE00000000000000",
            ingested_at: "2026-03-01 00:00:00",
            scored_at: "2026-03-01 00:00:00",
            run_at: "2026-03-01 00:00:00",
        },
    )
    .unwrap();
    let count = |sql: &str| -> usize { session.query_strings(sql).unwrap()[0][0].parse().unwrap() };
    let crm_records = count("select count(*) from lake.main.acct_int_std_records");
    assert!(crm_records > 0);

    // Incremental match: the vendors batch is the delta, scored against the
    // account corpus (run_match_partial's account arm).
    let vendors = read("vendors");
    let vendor_rows = vendors.lines().skip(1).filter(|l| !l.is_empty()).count();
    er_cli::run_ingest(
        &session,
        &config,
        "vendors",
        &vendors,
        "01ACCTINCRBATCH0000000000000",
        "2026-03-02 00:00:00",
        false,
    )
    .unwrap();
    er_cli::run_standardize(&session, &config, "2026-03-02 00:00:00").unwrap();
    let delta = er_cli::run_match_incremental(
        &session,
        &config,
        &model,
        config.thresholds.review_low,
        "01ACCTINCRBATCH0000000000000",
        "2026-03-02 00:00:00",
    )
    .unwrap();
    assert_eq!(delta.mode, "incremental", "{:?}", delta.full_reason);
    assert_eq!(
        delta.delta_records, vendor_rows,
        "exactly the vendors batch is scored"
    );
    assert_eq!(delta.corpus_records, crm_records + vendor_rows);
    assert!(
        count(
            "select count(*) from lake.main.match_scores s \
             join lake.main.acct_int_std_records a on a.record_key = s.rec_a_key"
        ) > 0,
        "the scores pair account records"
    );

    // The correction pass on the account lake re-resolves and re-assembles.
    er_cli::run_correct(
        &session,
        &config,
        "01ACCTINCRCORRECT00000000000",
        "2026-03-03 00:00:00",
    )
    .unwrap();
    let entities = count("select count(distinct entity_id) from lake.main.entity_membership");
    let goldens = count("select count(*) from lake.main.acct_golden_records");
    assert_eq!(
        goldens, entities,
        "one account golden row per entity after correction"
    );
    assert_eq!(
        count("select count(*) from lake.main.entity_membership"),
        crm_records + vendor_rows,
        "every account record is a member"
    );

    // `er profile` with `account: true`: the account standardized and golden
    // relations, never the person ones.
    for (subject, column) in [
        (er_cli::profile::Subject::Standardized, "domain_norm"),
        (er_cli::profile::Subject::Golden, "company_name"),
    ] {
        let report = er_cli::profile::run_profile(
            &session,
            &er_cli::profile::ProfileInputs {
                subject,
                source: None,
                tier: 1,
                options: &dedupe_core::profile::ProfileOptions {
                    exact_distinct: true,
                    sample: None,
                },
                account: true,
                captured_at: "2026-03-04 00:00:00",
                ingest_batch_id: None,
                grain: None,
            },
        )
        .unwrap();
        assert!(report.row_count > 0, "{}", report.subject);
        let columns: Vec<&str> = report
            .columns
            .iter()
            .map(|c| c.column_name.as_str())
            .collect();
        assert!(columns.contains(&column), "{}: {columns:?}", report.subject);
        assert!(
            !columns.contains(&"given_name"),
            "{}: {columns:?}",
            report.subject
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Resolve a scenario at `bits` with `cfg`, optionally with TF on `phone_e164`
/// (#1360). The TF snapshot is computed from the corpus itself: pass 1 runs
/// without TF and its standardized phones give each value's frequency; pass 2
/// scores on a fresh lake with `tf: true` against that snapshot.
fn resolve_with_phone_tf(
    scenario: &str,
    tag: &str,
    bits: f64,
    cfg: &str,
    am: f64,
    tf_on: bool,
) -> BTreeSet<BTreeSet<String>> {
    let tmp = std::env::temp_dir().join(format!(
        "er_cli_tf1360_{scenario}_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let deliveries: Vec<(String, String)> = ["crm", "vendors", "billing"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("{scenario}/base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let mut config = load_config_str(&std::fs::read_to_string(repo_fixture(cfg)).unwrap()).unwrap();
    config.thresholds.full_agreement_bits = Some(bits);
    config.thresholds.auto_merge = am;
    let run = |dir: &str, config: &er_config::Config, tf_csv: &Path| {
        std::fs::create_dir_all(tmp.join(dir).join("data")).unwrap();
        let session = er_cli::open_lake(
            &tmp.join(dir).join("catalog.ducklake").to_string_lossy(),
            &tmp.join(dir).join("data").to_string_lossy(),
        )
        .unwrap();
        let compiled = er_compile::compile(config).unwrap();
        er_cli::run_all(
            &session,
            config,
            &er_cli::PipelineInputs {
                mode: "full",
                rebuild_reason: None,
                segment: None,
                lexicon: &[],
                ignore_words: &[],
                deliveries: &deliveries,
                model: &er_cli::MatchModel {
                    settings_json: &compiled.model_json,
                    tf_csv_path: tf_csv,
                    model_version: "acct_tf",
                    tf_snapshot_id: "TF1360",
                },
                run_id: "01ACCTTF1360000000000000000",
                ingested_at: "2026-03-01 00:00:00",
                scored_at: "2026-03-02 00:00:00",
                run_at: "2026-03-03 00:00:00",
            },
        )
        .unwrap();
        session
    };
    let empty_tf = repo_fixture("acct_model_v1.tf.csv");
    let s1 = run("p1", &config, Path::new(&empty_tf));
    let tf_csv = tmp.join("tf.csv");
    let rows = s1.query_strings("select phone_e164, count(*) * 1.0 / sum(count(*)) over () from lake.main.acct_int_std_records where phone_e164 is not null group by 1 order by 1").unwrap();
    let mut csv = String::from("model_version,tf_snapshot_id,column_name,value,tf_value\n");
    for r in &rows {
        use std::fmt::Write as _;
        writeln!(csv, "acct_tf,TF1360,phone_e164,{},{}", r[0], r[1]).unwrap();
    }
    std::fs::write(&tf_csv, csv).unwrap();
    let session = if tf_on {
        drop(s1);
        config.comparisons.get_mut("phone_e164").unwrap().tf = true;
        run("p2", &config, &tf_csv)
    } else {
        s1
    };
    let pairs: Vec<(String, String)> = session
        .query_strings(
            "select entity_id, record_key from lake.main.entity_membership order by record_key",
        )
        .unwrap()
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    drop(session);
    let _ = std::fs::remove_dir_all(&tmp);
    partition(&pairs)
}

/// #1360: term frequencies on `phone_e164` widen the account scale window.
///
/// Without them the two corpora agree only on 44–48 bits: below, `acct_10`
/// misses a true pair; above, `acct_16`'s shared switchboard fuses two
/// companies. With a TF snapshot that carries the phone frequencies, the
/// switchboard number — shared by four records — is down-weighted, and both
/// corpora resolve as designed from 56 to 70 bits (`acct_10` breaks above 70,
/// `acct_16` above 100). Measured over 36–130 bits; the two ends are pinned.
#[test]
fn phone_tf_widens_the_account_scale_window() {
    if !enabled() {
        eprintln!("skipping Account scale (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let gray: BTreeSet<String> = ["crm:c12", "vendors:v12"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    for (scenario, cfg) in [
        ("acct_10", "acct_10/config_domain_jw.yaml"),
        ("acct_16", "acct_16/config_domain_jw.yaml"),
    ] {
        let mut expected = truth_partition(scenario);
        if scenario == "acct_16" {
            // The designed-marginal pair stays apart at every scale.
            expected.remove(&gray);
            expected.insert(BTreeSet::from(["crm:c12".to_string()]));
            expected.insert(BTreeSet::from(["vendors:v12".to_string()]));
        }
        for bits in [56.0, 70.0] {
            let got = resolve_with_phone_tf(
                scenario,
                &format!("w{}", bits as i64),
                bits,
                cfg,
                0.99,
                true,
            );
            assert_eq!(got, expected, "{scenario} at {bits} bits with phone TF");
        }
    }
    // And without TF, 56 bits is past the window: the switchboard fuses.
    let fused: BTreeSet<String> = ["crm:c6", "vendors:v6", "crm:c7", "vendors:v7"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let no_tf = resolve_with_phone_tf("acct_16", "w56off", 56.0, JW16_CFG, 0.99, false);
    assert!(
        no_tf.contains(&fused),
        "without TF, 56 bits fuses the switchboard: {no_tf:?}"
    );
}

/// #1612 acceptance: a contacts file mapped into an account dataset raises a
/// grain warning that names the column evidence — the repeating company column
/// and the person-shaped columns beside it.
#[test]
fn acct_a_contacts_file_raises_a_grain_warning_naming_its_evidence() {
    if !enabled() {
        eprintln!("skipping Account DuckLake e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("er_cli_acct_grain_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    let session = er_cli::open_lake(&catalog, &data_path).unwrap();
    let config =
        load_config_str(&std::fs::read_to_string(repo_fixture("acct_base/config.yaml")).unwrap())
            .unwrap();
    let spec = config.sources["crm"].clone();

    // Five companies, eight contacts each: one row per PERSON, mapped as if it
    // were one row per account.
    let mut csv = format!(
        "{},first_name,last_name,title,{},{},{},{},{},{},{},{}\n",
        spec.record_id_column,
        spec.columns["company_name"],
        spec.columns["domain"],
        spec.columns["phone"],
        spec.columns["addr_street"],
        spec.columns["addr_city"],
        spec.columns["addr_region"],
        spec.columns["addr_postal"],
        spec.updated_at_column,
    );
    for company in 0..5 {
        for person in 0..8 {
            use std::fmt::Write as _;
            let _ = writeln!(
                csv,
                "K{company}{person},First{person},Last{company}{person},Buyer,Company {company},\
                 company{company}.example,555-010{company},{company} Main St,Springfield,IL,\
                 6270{company},2024-01-0{} 00:00:00",
                person % 9 + 1
            );
        }
    }
    er_cli::run_ingest(
        &session,
        &config,
        "crm",
        &csv,
        "01BATCH000000000000CONTACTS",
        "2026-01-01 00:00:00",
        false,
    )
    .unwrap();
    let report = er_cli::profile::run_profile(
        &session,
        &er_cli::profile::ProfileInputs {
            subject: er_cli::profile::Subject::Raw,
            source: Some("crm"),
            tier: 1,
            options: &dedupe_core::profile::ProfileOptions {
                exact_distinct: true,
                sample: None,
            },
            account: true,
            captured_at: "2026-01-02 00:00:00",
            ingest_batch_id: None,
            grain: Some(er_cli::profile::SourceGrain {
                entity_type: config.entity_type,
                spec: &spec,
            }),
        },
    )
    .unwrap();
    let grain: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.code == "P015")
        .collect();
    assert_eq!(grain.len(), 1, "{:?}", report.findings);
    let f = grain[0];
    assert_eq!(f.severity, "warning");
    assert!(!f.blocks, "a grain mismatch advises");
    for needle in [
        "8.0 rows per value",
        "`first_name`",
        "`last_name`",
        "`title`",
        "one golden record per account",
    ] {
        assert!(f.message.contains(needle), "{needle}: {}", f.message);
    }
    assert!(
        report.findings.iter().all(|f| !f.blocks),
        "unique keys and a complete mapping block nothing: {:?}",
        report.findings
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
