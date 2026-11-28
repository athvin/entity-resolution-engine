//! The score scale is one global constant, and the two committed reference
//! models disagree sharply about what it should be.
//!
//! `DEFAULT_FULL_AGREEMENT_BITS = 60.0` is not a guess — its doc comment records
//! the derivation: "summing the committed trained model's own exact-level Bayes
//! factors across its six comparisons comes to roughly 60 bits", confirmed by a
//! grid search over `base_10` where 20 bits under-merges (18 clusters where
//! there are 10) and 120 bits over-merges (9). That derivation is sound, and the
//! first test here reproduces it: the committed **person** model measures 59.9.
//!
//! The second test is the finding. The committed **account** model measures
//! **21.8** bits over its four comparisons, and `compile` hands every config the
//! same 60 — `compile_with` never consults `config.entity_type`, and the only
//! production entry point is `compile`, which passes `CompileOptions::default()`.
//! So an account config is compiled roughly 2.7x louder than its own reference
//! model, in the direction the constant's own doc comment calls the more
//! expensive mistake: "louder is not safer. Over-weighting trades missed
//! duplicates for false merges."
//!
//! This is deliberately a *measurement*, not a fix. The person number earned its
//! value from two independent legs — the reference-model sum AND a cluster-count
//! grid search over a corpus with known truth — and only the first can be run
//! for accounts today.
//!
//! The precise reason, since an earlier version of this comment got it wrong by
//! claiming no account fixture existed: there IS an account config
//! (`er-standardize/tests/fixtures/acct_test.yaml`) and an account corpus
//! (`fixtures/static/acct_base`, which `acct_e2e` resolves to 4 entities from 7
//! records). What `acct_base` does not have is `base_10`'s `truth.csv` and
//! `traps.csv` — a declared ground truth and the deliberate edge cases that make
//! a cluster-count grid search mean something. Seven trap-free records is too
//! thin to calibrate a constant that moves every account tenant's scoring; it
//! would look like evidence while being weak.
//!
//! The grid-search harness itself is no longer missing — `lake_e2e`'s
//! `the_score_scale_constant_sits_inside_its_calibrated_region` runs it, and now
//! that `compile` reads `thresholds.full_agreement_bits` it can be pointed at
//! any corpus. Closing the account gap needs an account corpus with truth, not
//! new machinery. Recording it is what this file is for.

use dedupe_core::Settings;
use dedupe_core::model::TrainedModel;
use er_compile::CompileOptions;
use er_config::load_config_str;

const TEST_YAML: &str = include_str!("../../er-config/tests/fixtures/test.yaml");

/// The one committed account config. It lives under `er-standardize` rather than
/// beside the person fixture, which is a large part of why the compile tests had
/// no account coverage until one went looking for it.
const ACCOUNT_YAML: &str = include_str!("../../er-standardize/tests/fixtures/acct_test.yaml");

/// Load one of the committed reference models from `fixtures/static/`.
fn committed_model(name: &str) -> TrainedModel {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join("fixtures/static")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    TrainedModel::new(
        Settings::from_json_str(&text)
            .unwrap_or_else(|e| panic!("parsing {}: {e}", path.display())),
    )
}

/// The full-agreement bits of whatever `compile` produces for this config.
fn compiled_bits(yaml: &str) -> f64 {
    let config = load_config_str(yaml).expect("the config parses");
    let compiled = er_compile::compile(&config).expect("the config compiles");
    let settings = Settings::from_json_str(&compiled.model_json).expect("the output parses");
    TrainedModel::new(settings).full_agreement_bits().total_bits
}

#[test]
fn the_person_constant_is_what_the_person_model_measures() {
    let model = committed_model("model_test_v1.json");
    let agreement = model.full_agreement_bits();
    let assumed = CompileOptions::default().full_agreement_bits;

    assert_eq!(
        agreement.per_field.len(),
        6,
        "the person reference model has six comparisons: {:?}",
        agreement.per_field
    );
    // Every field's strongest level is its exact match, which is what makes
    // "exact-level Bayes factors" in the constant's doc comment the same
    // quantity this measures.
    for field in &agreement.per_field {
        assert!(
            field.label_for_charts.starts_with("Exact match on"),
            "the strongest level should be the exact one, got {:?} for {}",
            field.label_for_charts,
            field.comparison_name
        );
    }
    assert!(
        (agreement.total_bits - assumed).abs() < 1.0,
        "the constant is supposed to BE this measurement: model {:.3} bits vs assumed \
         {assumed:.1}",
        agreement.total_bits
    );
}

#[test]
fn the_account_model_measures_far_less_than_the_compiler_assumes() {
    let account = committed_model("acct_model_v1.json").full_agreement_bits();
    let person = committed_model("model_test_v1.json").full_agreement_bits();
    let assumed = CompileOptions::default().full_agreement_bits;

    assert_eq!(
        account.per_field.len(),
        4,
        "the account reference model has four comparisons: {:?}",
        account.per_field
    );

    // The assertion is a bound rather than a point, so this does not have to be
    // re-tuned every time the reference model is retrained — it fails only if
    // the gap closes (good news, and worth being told about) or inverts.
    assert!(
        account.total_bits < assumed / 2.0,
        "the finding this file records is that the account model is far quieter than the \
         assumption: account {:.3} bits vs assumed {assumed:.1}. If this now passes \
         comfortably, re-read the module comment — the gap may have been closed on purpose, \
         in which case delete this test rather than loosening it.",
        account.total_bits
    );
    assert!(
        account.total_bits < person.total_bits,
        "...and quieter than the person model the constant was calibrated on: account {:.3} \
         vs person {:.3}",
        account.total_bits,
        person.total_bits
    );
}

#[test]
fn the_compiled_scale_follows_entity_type() {
    // The same config compiled as a person and as an account. Until #663 the
    // two came out identical — the scale was entity-blind, the mechanism behind
    // the gap the test above measures. Now an account config that declares no
    // scale compiles at the account default.
    assert_eq!(
        TEST_YAML.matches("\nentity_type:").count(),
        0,
        "the fixture is a person config by omission; this test adds the key itself"
    );
    let as_person = compiled_bits(TEST_YAML);
    let as_account = compiled_bits(&format!("entity_type: account\n{TEST_YAML}"));

    // A compiled model's full agreement IS the scale it was compiled at: the
    // strongest level of each equally-weighted field earns the field's whole
    // share, so the shares sum back to the constant.
    let person_default = CompileOptions::default().full_agreement_bits;
    assert!(
        (as_person - person_default).abs() < 1e-6,
        "a person config compiles at the person default: {as_person:.6} vs {person_default:.1}"
    );
    assert!(
        (as_account - er_compile::ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS).abs() < 1e-6,
        "an account config compiles at the account default: {as_account:.6} vs {:.1}",
        er_compile::ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS
    );
}

#[test]
fn a_real_account_config_compiles_at_the_account_scale() {
    // A genuine account config, not a person config with `entity_type` flipped.
    // Until #663 it inherited the person scale (60) — 2.7x what the account
    // reference model measures — and two account corpora with declared truth
    // showed that over-merging distinct companies. It now compiles at the
    // account default, which those corpora bound.
    let config = load_config_str(ACCOUNT_YAML).expect("the account fixture parses");
    assert_eq!(
        config.entity_type,
        er_config::EntityType::Account,
        "this test is pointless unless the fixture really is an account config"
    );

    let bits = compiled_bits(ACCOUNT_YAML);
    assert!(
        (bits - er_compile::ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS).abs() < 1e-6,
        "a real account config compiles to the account scale: {bits:.6} vs {:.1}",
        er_compile::ACCOUNT_DEFAULT_FULL_AGREEMENT_BITS
    );
    assert!(
        bits < CompileOptions::default().full_agreement_bits,
        "and quieter than the person scale it used to inherit"
    );

    // Still louder than the reference model's own measurement (21.8): the
    // corpora show that at ~22 bits true duplicates are missed (acct_10 at 21.8
    // resolves 13 clusters of 10). The reference model's figure is a lower
    // bound, not the answer — recorded so the gap stays visible.
    let measured = committed_model("acct_model_v1.json")
        .full_agreement_bits()
        .total_bits;
    assert!(
        bits > measured,
        "the account default sits above what acct_model_v1 measures: compiled {bits:.1}, \
         measured {measured:.3}"
    );
}

#[test]
fn a_config_can_declare_its_own_scale() {
    // The third step of measure -> report -> act. #604 measured what a corpus
    // supports and reported it; this is where that measurement can be used.
    // Before it, `compile_with` was the seam for a different scale and had no
    // production caller, so the defaults were global in practice however
    // corpus-dependent their doc comments said they were.
    let assumed = CompileOptions::default().full_agreement_bits;
    assert!(
        (compiled_bits(TEST_YAML) - assumed).abs() < 1e-6,
        "the fixture declares no scale, so it inherits the default"
    );

    // 22 bits is roughly what the committed ACCOUNT model measures, which is
    // the case that motivated this. Set on the parsed config rather than by
    // appending YAML, because a second `thresholds:` block would be a duplicate
    // key rather than an override.
    let mut config = load_config_str(TEST_YAML).unwrap();
    config.thresholds.full_agreement_bits = Some(22.0);
    let compiled = er_compile::compile(&config).expect("a declared scale compiles");
    let settings = Settings::from_json_str(&compiled.model_json).expect("output parses");
    let bits = TrainedModel::new(settings).full_agreement_bits().total_bits;

    assert!(
        (bits - 22.0).abs() < 1e-6,
        "a declared scale must reach the compiled model: got {bits:.6}"
    );
    assert!(
        (bits - assumed).abs() > 1.0,
        "and it must actually differ from the default, or this test is vacuous"
    );

    // The disagreement ratio travels the same way, checked through the
    // `CompileOptions` the config resolves to rather than through a level's m/u,
    // because the ELSE arm's weight is what it moves.
    let mut ratio_only = load_config_str(TEST_YAML).unwrap();
    ratio_only.thresholds.disagreement_ratio = Some(0.5);
    let opts = CompileOptions::from_config(&ratio_only);
    assert!((opts.disagreement_ratio - 0.5).abs() < f64::EPSILON);
    assert!(
        (opts.full_agreement_bits - assumed).abs() < f64::EPSILON,
        "setting one half must not disturb the other"
    );
}

#[test]
fn a_nonsensical_declared_scale_is_refused() {
    // Both failure modes are silent in the OUTPUT, which is why they are
    // refused rather than clamped: at zero bits nothing merges and the run
    // reports "no duplicates", and at a negative ratio agreement becomes
    // evidence against a match, so the model works backwards while still
    // producing scores that look like scores.
    for (bits, ratio, want) in [
        (Some(0.0), None, "full_agreement_bits"),
        (Some(-60.0), None, "full_agreement_bits"),
        (Some(5_000.0), None, "full_agreement_bits"),
        (None, Some(-0.2), "disagreement_ratio"),
        (None, Some(1.5), "disagreement_ratio"),
    ] {
        let mut config = load_config_str(TEST_YAML).unwrap();
        config.thresholds.full_agreement_bits = bits;
        config.thresholds.disagreement_ratio = ratio;
        let err = er_compile::compile(&config)
            .expect_err("a nonsensical scale must be refused at compile, so publish refuses it");
        let text = err.to_string();
        assert!(
            text.contains(want),
            "the refusal must name the field: bits={bits:?} ratio={ratio:?} gave {text}"
        );
    }

    // And the boundary values that ARE meaningful still compile, so the guard
    // is not quietly rejecting usable configs.
    for (bits, ratio) in [(Some(1.0), None), (None, Some(0.0)), (None, Some(1.0))] {
        let mut config = load_config_str(TEST_YAML).unwrap();
        config.thresholds.full_agreement_bits = bits;
        config.thresholds.disagreement_ratio = ratio;
        assert!(
            er_compile::compile(&config).is_ok(),
            "bits={bits:?} ratio={ratio:?} is extreme but meaningful and must compile"
        );
    }
}

#[test]
fn the_compiler_records_whether_the_scale_was_declared() {
    // A reader of a compiled model otherwise cannot tell a deliberate scale
    // from an inherited one, and those warrant different amounts of trust.
    let defaulted = er_compile::compile(&load_config_str(TEST_YAML).unwrap()).unwrap();
    assert!(
        defaulted
            .notes
            .iter()
            .any(|n| n.contains("score scale") && n.contains("a global default")),
        "{:?}",
        defaulted.notes
    );

    let mut config = load_config_str(TEST_YAML).unwrap();
    config.thresholds.full_agreement_bits = Some(22.0);
    let declared = er_compile::compile(&config).unwrap();
    assert!(
        declared
            .notes
            .iter()
            .any(|n| n.contains("score scale") && n.contains("declared by this config")),
        "{:?}",
        declared.notes
    );
}

#[test]
fn the_compiler_records_the_scale_it_assumed() {
    // Because the assumption is otherwise invisible in the artifact: the saved
    // model carries m/u values with no trace of the number they were derived
    // from, and a reviewer comparing two tenants' models cannot tell that both
    // inherited one global default.
    let config = load_config_str(TEST_YAML).unwrap();
    let compiled = er_compile::compile(&config).unwrap();
    let note = compiled
        .notes
        .iter()
        .find(|n| n.contains("score scale"))
        .unwrap_or_else(|| panic!("the scale must be noted: {:?}", compiled.notes));
    assert!(
        note.contains("60 bits") && note.contains("not a measurement of your data"),
        "the note must name the number AND that it is an assumption: {note}"
    );
}
