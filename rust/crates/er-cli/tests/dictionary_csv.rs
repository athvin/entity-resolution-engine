//! #856: the one dictionary reader the CLI, the dispatcher's work order and the
//! resolve probe share. Before it, the dispatcher seeded the header row as a
//! pair and the probe skipped it untrimmed, so the run fingerprint and the probe
//! hashed one uploaded file three different ways.

use er_cli::{parse_dictionary_csv, read_dictionary_file};

#[test]
fn the_header_row_is_never_a_pair() {
    let rows = parse_dictionary_csv("variant_a,variant_b\nbob,robert\n", false, "lex").unwrap();
    assert!(
        rows.iter()
            .all(|(a, b)| a != "variant_a" && b != "variant_b"),
        "{rows:?}"
    );
    assert_eq!(rows.len(), 1, "{rows:?}");
    let words = parse_dictionary_csv("word,dictionary\ninc,company\n", true, "iw").unwrap();
    assert!(words.iter().all(|(w, _)| w != "word"), "{words:?}");
    assert_eq!(words.len(), 1, "{words:?}");
}

#[test]
fn padding_order_and_duplicates_do_not_change_the_result() {
    let tidy = parse_dictionary_csv(
        "variant_a,variant_b\nbob,robert\nbeth,elizabeth\n",
        false,
        "a",
    )
    .unwrap();
    let messy = parse_dictionary_csv(
        "variant_a,variant_b\n  beth , elizabeth\nbob,robert\nbob,robert\n",
        false,
        "b",
    )
    .unwrap();
    assert_eq!(
        tidy, messy,
        "the fingerprint must hash a file's meaning, not its layout"
    );
}

#[test]
fn a_malformed_row_is_refused_naming_the_row() {
    let err = parse_dictionary_csv("variant_a,variant_b\nbob\n", false, "lex.csv").unwrap_err();
    assert!(format!("{err:#}").contains("lex.csv row 2"), "{err:#}");
    let blank = parse_dictionary_csv("variant_a,variant_b\nbob,robert\n\n", false, "lex.csv");
    assert!(blank.is_err(), "a blank row is refused, not skipped");
}

#[test]
fn an_absent_file_is_an_empty_dictionary() {
    let path = std::env::temp_dir().join(format!("er_dict_absent_{}.csv", std::process::id()));
    assert_eq!(read_dictionary_file(&path, false).unwrap(), Vec::new());
}
