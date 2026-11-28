//! The one lexicon / ignore-words CSV reader (#856).

/// Parse a lexicon (`variant_a,variant_b`) or ignore-words (`word,dictionary`)
/// CSV — the ONE reader for both files (#856). The writers always emit a header
/// row, so the first row is skipped; every field is trimmed and canonicalized
/// (`er_std::lexicon::canonical_pair` / `ignore_words::canonical_row`), and the
/// rows come back sorted and de-duplicated, so the run fingerprint's hash of a
/// file does not depend on its row order, padding or header. The CLI, the
/// dispatcher's work-order resolver and the resolve probe all call this.
///
/// # Errors
/// A blank row, a row without exactly two fields, a field with a comma or a
/// control character, or a row the canonicalizer refuses — naming `origin`
/// and the row.
pub fn parse_dictionary_csv(
    text: &str,
    ignore_words: bool,
    origin: &str,
) -> anyhow::Result<Vec<(String, String)>> {
    use anyhow::Context as _;
    for (line, raw) in text.lines().enumerate().skip(1) {
        anyhow::ensure!(
            !raw.trim().is_empty(),
            "{origin} row {}: blank dictionary row",
            line + 1
        );
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(text.as_bytes());
    let mut rows = std::collections::BTreeSet::new();
    for (index, record) in reader.records().enumerate() {
        let row = index + 2;
        let record = record.with_context(|| format!("{origin} row {row}"))?;
        anyhow::ensure!(
            record.len() == 2,
            "{origin} row {row}: expected exactly two fields"
        );
        let (a, b) = (&record[0], &record[1]);
        anyhow::ensure!(
            [a, b]
                .iter()
                .all(|value| !value.contains(',') && !value.chars().any(char::is_control)),
            "{origin} row {row}: dictionary fields must not contain commas or control characters"
        );
        let pair = if ignore_words {
            anyhow::ensure!(
                a.split_whitespace().count() == 1,
                "{origin} row {row}: ignore word must be a single token"
            );
            er_std::ignore_words::canonical_row(a, b)
                .map_err(|error| anyhow::anyhow!("{origin} row {row}: {error}"))?
        } else {
            er_std::lexicon::canonical_pair(a, b)
                .map_err(|error| anyhow::anyhow!("{origin} row {row}: {error}"))?
        };
        rows.insert(pair);
    }
    Ok(rows.into_iter().collect())
}

/// Read a lexicon or ignore-words file through [`parse_dictionary_csv`],
/// treating an absent file as an empty dictionary — the shape the dispatcher
/// and the resolve probe have always had (an org with no upload has no file).
///
/// # Errors
/// An unreadable file other than a missing one, or any row
/// [`parse_dictionary_csv`] refuses.
pub fn read_dictionary_file(
    path: &std::path::Path,
    ignore_words: bool,
) -> anyhow::Result<Vec<(String, String)>> {
    use anyhow::Context as _;
    match std::fs::read_to_string(path) {
        Ok(text) => parse_dictionary_csv(&text, ignore_words, &path.display().to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}
