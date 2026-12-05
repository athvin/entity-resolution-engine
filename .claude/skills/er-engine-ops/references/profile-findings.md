# Profile findings

> **Generated** from the registry in `rust/crates/er-profile/src/rules/`.
> Do not hand-edit — `er-profile`'s own test byte-compares this file.

A profile describes a corpus; a finding says what about it is worth acting on. Almost nothing here refuses a dataset — whether a 70%-empty column is a defect or simply how that source works is the data owner's call, so a rule reports rather than blocks. The exception is a source whose record key would lose rows (a repeated or blank key): those rules are marked **blocks**, and `config/validate` and publish refuse the config until the key is fixed.

## Contents

| Code | Severity | Invariant |
|---|---|---|
| P001 | warning | a profiled column holds at least one value |
| P002 | warning | a column used for matching is populated in at least half its rows |
| P003 | warning | no single value covers a large share of a column |
| P004 | error | a column holds no placeholder values standing in for absence |
| P005 | warning | a column's values do not collapse substantially under normalization |
| P006 | info | a text column holding a single consistent type is compared as that type |
| P007 | warning | a column holds more than one distinct value |
| P008 | error | a near-unique column is actually unique |
| P009 | warning | at least one column is a usable blocking key on its own |
| P010 | info | the most selective usable blocking key is named with its cost |
| P011 | warning | a column's fill rate dropped enough to cost real matching reach |
| P012 | warning | a column appeared or disappeared since the previous profile |
| P013 | error, blocks | a source's record key is unique within a delivery |
| P014 | error, blocks | a source's record key column is delivered and populated on every row |
| P015 | warning | a source delivers about one row per entity of the dataset's grain |
| P016 | error, blocks | a source maps each canonical attribute from exactly one column |
| P017 | warning | every column a source mapping names is in the source's latest delivery |

## P001 — a profiled column holds at least one value

*warning*

An entirely empty column is reported separately from a mostly-empty one because the two call for different actions and because the arithmetic of the second hides the first: a fill rate of 0% and a fill rate of 3% both read as "low", but only one of them means the field is never populated and is safe to drop from the mapping entirely. It is also the single most common consequence of a mis-mapped column — a source column spelled slightly wrong produces a canonical attribute that is empty in every row, and nothing else in the pipeline will say so. Counting blank apart from NULL is what makes this detectable at all: ingest lands every delivered value as a JSON string, so an empty cell arrives as '' and a NULL-only check would call the column fully populated.

**Quiet on:** `email`: 1000 rows read, 940 populated — 94% full.

**Fires on:** `middle_name`: 1000 rows read, 0 populated. Every row is NULL or blank, so the column is carrying no information and any comparison on it is pure cost.

## P002 — a column used for matching is populated in at least half its rows

*warning*

Sparsity costs recall silently and quadratically. An equality is never true of a NULL, so a blocking key on a column with fill rate `f` reaches only `f^2` of the corpus's pairs — at 41% full that is 17%, and the other 83% of pairs are not scored, not reviewed, and not reported anywhere. The square is the part people get wrong: a column that is "only" 40% empty feels tolerable and actually discards nearly two thirds of the pairs. The same sparsity also degrades training, because a comparison level that almost never fires accumulates too few observations to estimate from, and an unobserved level is read as a tiny probability rather than as an absence of evidence. This rule reports the fill rate and the implied pair loss together, because the second is the number that makes the first actionable.

**Quiet on:** `phone_e164`: 1000 rows, 820 populated — 82% full, so a key on it still reaches about 67% of all pairs.

**Fires on:** `addr_postal`: 1000 rows, 410 populated — 41% full. A blocking key on this column can never reach 83% of the corpus's pairs, because both endpoints of a pair have to carry the value.

## P003 — no single value covers a large share of a column

*warning*

Blocking cost is not driven by the average block, it is driven by the largest one. Pairs inside a block grow with its square, so a value covering share `s` of `n` rows contributes on the order of `(s*n)^2 / 2` comparisons by itself — which means one pathological value can dominate a run while the column's total pair count still looks affordable. The classic shape is a placeholder: every record with a blank-but-present postcode lands in one enormous block. The same skew also defeats match weighting unless term-frequency adjustment is switched on for the column, because agreeing on a value half the corpus shares is weak evidence being scored as though it were strong. Reported with the value and its share so the fix — exclude it, normalize it, or enable TF — can be chosen rather than guessed.

**Quiet on:** `surname`: the most frequent value is `Jones` at 23 of 819 rows (2.8%) — a long tail, no single block worth worrying about.

**Fires on:** `addr_city`: the most frequent value covers 31% of rows. Blocking on this column would generate roughly 5% of the entire cartesian product from that one value.

## P004 — a column holds no placeholder values standing in for absence

*error*

A placeholder is worse than a NULL, because it is a value: `unknown` equals `unknown`, so every record carrying it agrees with every other one. That turns absence into positive evidence of a match — the records block together, score as agreeing on the field, and the resulting cluster is wrong in a way no threshold can fix, because the model was told the truth about what it was given. A NULL, by contrast, is handled correctly everywhere: it fails the equality, lands on the null comparison level, and contributes nothing. So the remedy is almost always to map the placeholder to NULL at standardization rather than to tune anything. The threshold is deliberately low because this is a correctness problem at any volume, and the placeholder list is deliberately short because a longer one starts matching real surnames and place names. Graded `error` rather than `warning` because the consequence is a WRONG RESULT and not a cost: records sharing nothing but their missing data get merged, and an over-merge is the expensive mistake in entity resolution — far harder to notice, and far harder to undo, than a duplicate left behind.

**Quiet on:** `addr_region`: top values are `CA`, `TX`, `NY` — all real.

**Fires on:** `phone`: 4% of rows hold the literal `unknown`. Those records all compare equal to each other on phone and will be pulled into the same block and scored as agreeing.

## P005 — a column's values do not collapse substantially under normalization

*warning*

This is the one finding a raw distinct count actively hides. A column holding `New York`, `new york` and `New  York` looks healthy — three distinct values, high cardinality, a promising blocking key — and is in fact one city spelled three ways. The consequence is a recall loss that nothing else reports: an exact-match blocking key separates the variants into different blocks, so those records are never compared, never scored, and never appear in a review queue. Comparing the distinct count before and after lowercasing, trimming and collapsing internal whitespace is what makes it visible, and it is cheap because both counts come from the same pass. The remedy is a standardization transform, not a looser comparator: normalizing once at ingest fixes blocking too, whereas a fuzzy comparison level only helps pairs that blocking already produced.

**Quiet on:** `email`: 428 distinct raw, 428 distinct normalized — already clean.

**Fires on:** `addr_city`: 216 distinct raw, 180 distinct normalized. 36 of the distinct values (17%) differ from another only by case or spacing, so `New York`, `new york` and `New  York` are being treated as three different cities.

## P006 — a text column holding a single consistent type is compared as that type

*info*

Ingest stores every delivered value as text, so the declared type says nothing at all about content and type conformance is the only evidence of what a column actually holds. A column where every value parses as a date is a date being compared with string equality, and string equality on dates is wrong in a specific and silent way: `1990-01-02` and `1990-1-2` are the same day and different strings, while `02/01/1990` and `01/02/1990` are different days and equally plausible spellings. The same applies to numbers, where leading zeros and thousands separators decide equality. This is reported as information rather than a warning because text may be exactly right — an identifier that happens to be all digits must stay text or it loses its leading zeros — so the rule names what it found and leaves the choice of a date-aware comparator or a cast to the person who knows what the field means.

**Quiet on:** `given_name`: 0% parses as a date, 0% as a number — text holding text.

**Fires on:** `dob`: 1000 of 1000 values parse as a date, but the column is text and is compared with string equality, so `1990-01-02` and `1990-1-2` are different people.

## P007 — a column holds more than one distinct value

*warning*

A constant column is the degenerate case of skew and deserves naming separately, because its two failure modes are both total rather than gradual. As a blocking key it is equivalent to no blocking at all: every record agrees, so the key produces the entire cartesian product, and on a corpus of any size that is the difference between a run and a runaway. As a comparison it contributes exactly the same weight to every pair, which shifts every score by a constant and changes no ranking — pure cost for zero discrimination. Neither shows up as an error anywhere: the run just gets slower or the model just gets less useful. Worth checking against the sampled flag too, since a narrow sample of a genuinely varied column can look constant.

**Quiet on:** `source_system`: 4 distinct values over 1000 rows — low cardinality, but it does discriminate.

**Fires on:** `country`: 1 distinct value over 1000 rows. Every record agrees, so a blocking key on it is the full cartesian product and a comparison on it contributes the same weight to every pair.

## P008 — a near-unique column is actually unique

*error*

A column that is almost but not quite unique is the signature of a broken record identifier, and it is dangerous precisely because it looks fine: 997 distinct values in 1000 rows reads as a healthy identifier, and the three collisions silently decide which version of a record survives ingest. Graded `error` for that reason: the outcome is not a slower run or a missed duplicate but a row that is simply gone, overwritten by whichever copy landed last. Reported only when the EXACT distinct count was computed, never from the approximate one — `approx_count_distinct` is a HyperLogLog and is wrong in both directions (measured at 978 on a column of 1000 genuinely distinct ids), so inferring uniqueness from it would both invent collisions that do not exist and miss the handful that do. That is why `ColumnShape::is_unique` returns an Option and this rule stays silent rather than guessing: a false alarm here sends someone hunting duplicates in a clean column, and a missed one leaves records overwriting each other. The near-unique threshold is itself a stand-in for config: which column is MEANT to identify a record is declared, and once this pass can read that declaration the right check is an exact one on that column, where any collision at all is a finding and no threshold is needed.

**Quiet on:** `surname`: 900 distinct values over 940 rows (96%) — varied, but nobody expected a name to identify a record, so no collision is implied.

**Fires on:** `crm_id`: 997 distinct values over 1000 populated rows (99.7%). Three ids repeat, so the column cannot identify a record and whichever row lands last wins.

## P009 — at least one column is a usable blocking key on its own

*warning*

This is the one question a profile exists to answer before a model is trained, and it cannot be answered one column at a time: whether the corpus is blockable depends on the BEST column, so a per-column rule would either say nothing or say it twelve times. When no single column clears both bars the remedy is a composite key — `surname` plus `addr_postal` where neither alone is selective enough — and knowing that before the first run is the difference between a configuration decision and a three-hour surprise. Two bars rather than one because the failure modes are opposite: a key that eliminates too few comparisons makes the run quadratic, and a key that is cheap because its column is mostly empty makes the run miss most of its pairs. Silent when the candidates were not measured, because an empty candidate list means the tier did not run, not that nothing qualified.

**Quiet on:** `email` eliminates 99.6% of comparisons and loses 8% of pairs to NULLs — a usable key on its own.

**Fires on:** Across 12 measured columns the best key still leaves 14% of all possible comparisons, and the only selective column is 71% empty. No single column will block this corpus; it needs a composite key.

## P010 — the most selective usable blocking key is named with its cost

*info*

A findings panel that only ever reports problems is a panel people learn to dread and then to skip. This one carries the answer: of the columns measured, here is the key to block on and here is what it will cost. It is `info` rather than a warning because nothing is wrong — it exists so the most actionable line in the profile is present whether or not anything else fired. 'Most selective' is the lowest pair count among the keys that clear BOTH bars, never the lowest overall: the cheapest key on a corpus is very often a column that is almost entirely empty, and recommending that would be recommending a key that cannot see the data.

**Quiet on:** (Nothing to report: this rule only speaks when a viable key exists, and what it says is which one.)

**Fires on:** `email` is the most selective usable key: 2,140,882 pairs, 99.6% of comparisons eliminated, 8% of pairs unreachable because the column is NULL.

## P011 — a column's fill rate dropped enough to cost real matching reach

*warning*

A source that starts sending a field less often is the most common way a pipeline silently stops matching: nothing errors, every stage succeeds, and the only evidence is that fewer records find their pair. Note the altitude — a raw profile covers everything that source has ever landed, not just the newest batch, so this reports the CORPUS moving rather than one delivery's composition. That damps the noise a small delivery would otherwise create, and it means a fill rate that moves here has moved for good. This fires on the DROP only — a column filling UP is good news and needs no warning — and it states the loss in pairs rather than in percentage points of fill, because reach is quadratic in fill and five points at the top of the range is a tenth of the column's usefulness. It stays quiet below 20% previous fill, where P002 has already said the column is mostly empty and saying it again as drift would be the same problem twice. A source that stops sending a mapped column entirely lands HERE and not in P012, which is worth knowing because it is the opposite of what the names suggest: landing writes a payload key for every column the config maps, whether or not the file carried it, so the column goes on existing with nothing in it. Measured, not assumed — dropping a mapped column from a delivery produces this finding and never a column-set change.

**Quiet on:** `email` was 94% filled in the previous profile and is 93% filled now — well inside the noise a delivery's composition creates.

**Fires on:** `email` fill fell from 95% to 71% since the previous profile, which costs 44% of the pairs a rule keyed on it could reach.

## P012 — a column appeared or disappeared since the previous profile

*warning*

What this does NOT fire on is the obvious guess, and the distinction was measured rather than reasoned about: a source that stops sending a mapped column still has that column in its profile, present and empty, because landing writes a payload key for every column the config maps. That case is P011. What reaches here is a change to the SHAPE the config declares — a mapping gaining or losing a column, or an entity's attribute set changing under the standardized and golden subjects. A disappearance is a warning because every comparison naming that attribute silently stops contributing and the corpus just resolves worse, with nothing failing. An appearance is `info`: not a problem, but a newly mapped column is the most likely thing to be worth checking, and nothing else in the product mentions it.

**Quiet on:** (Nothing to report: the delivery carried the same columns as the one before it.)

**Fires on:** `phone_e164` was in the previous profile and is absent from this one — any comparison or blocking rule naming it now has nothing to read.

## P013 — a source's record key is unique within a delivery

*error, blocks*

A record's identity is `source:id`, where the id comes from the column the source mapping names as `record_id_column`. When two rows of one delivery carry the same id they are the same record as far as every later stage is concerned: standardization keeps one version and the other row is gone — no error at ingest, no gap in a count anyone reads, just fewer records than were sent. That is why this rule blocks a publish rather than advising: everything downstream of a lost row is computed without it. The check is scoped to the source's LATEST delivery because the same key arriving again in a later delivery is an update, which is correct. The finding counts the repeated keys and the rows they cover and never lists the keys themselves — a record key is often an email or a customer number, and the count is all the remedy needs.

**Quiet on:** `AccountId` keys source `crm`: 1000 rows in its latest delivery, 1000 distinct keys.

**Fires on:** `Email` keys source `contacts`, but 37 key values each appear on more than one row (84 of 1000 rows). Rows that share a key collapse into one record and the others are lost without an error.

## P014 — a source's record key column is delivered and populated on every row

*error, blocks*

Ingest refuses a delivery with a row it cannot key, so a record-key column that the export does not carry, or leaves blank on some rows, fails every run against that source — minutes after the person who chose the column has moved on, in a job receipt rather than where the choice was made. The rule reads the latest delivery against the column the config names, which is what makes it useful before a publish: a draft that switches `record_id_column` to a column the data does not support is refused at validation instead of at the next import. Blank is counted apart from absent because the remedies differ — a misspelled column name is fixed in the mapping, a sparsely filled one in the source system.

**Quiet on:** `AccountId` keys source `crm` and is populated on all 1000 rows of its latest delivery.

**Fires on:** `CustomerNo` keys source `erp`, but it is blank on 12 of 1000 rows — a row without a key cannot be ingested or addressed.

## P015 — a source delivers about one row per entity of the dataset's grain

*warning*

An account dataset ends in one golden record per account. Feed it a contacts export and every company arrives as many rows, so what the engine merges are colleagues, and the golden record is a blend of five people's phone numbers attached to one company. Nothing fails — the run is green and the merge rate looks excellent — which is why it has to be said before the run. The signal is the column that identifies one entity at the grain (domain or company name for an account, email for a person) repeating in the latest delivery: three rows per value on its own, or one and a half when the delivery also carries columns shaped like a finer grain (a first name, a job title) in an account dataset. It warns rather than blocks because heavy duplication of the right grain looks the same from the counts — resolving duplicates is the product — and a gate that refused a genuinely messy accounts file would be a gate people learn to route around. The finding names the repeating column and the corroborating ones, so the reader can tell which case they are in.

**Quiet on:** Source `crm` in an account dataset: `Website` (domain) carries 980 distinct values over 1000 rows — 1.02 rows per account.

**Fires on:** Source `contacts` in an account dataset: `Company` (company_name) repeats 8.3 rows per value (1000 rows, 120 distinct) and the delivery carries person columns `FirstName`, `LastName`, `Title` — one row per contact, not one per account.

## P016 — a source maps each canonical attribute from exactly one column

*error, blocks*

A source mapping is a YAML map from canonical attribute to delivered column, and a YAML map that names a key twice does not fail to parse: the loader keeps the last entry and drops the rest without a word. So a mapping written as `email: Email` and, further down, `email: WorkEmail` matches on the work address alone, and the author — who wrote both lines — has no way to find out. The parsed config cannot see this, because by then the first line is gone; the rule reads the document text, which is why it runs at validation and publish and never in a profile. It blocks because the document says two things and the engine does one of them; the fix is to choose, or to clean the second column into the first with a transform.

**Quiet on:** Source `crm` maps `email: Email` once.

**Fires on:** Source `crm` maps `email` twice, to `Email` and then `WorkEmail` — YAML keeps the last, so `Email` is silently ignored.

## P017 — every column a source mapping names is in the source's latest delivery

*warning*

A mapping that names a column the export does not carry is not an error anywhere in the pipeline: ingest stores what arrived, standardization reads the missing column as empty, and the attribute is blank for every record from that source. The standardized profile eventually reports an empty column, one mapping away from the cause and with no source named. This rule says it at the source, against the latest delivery, naming the attribute and the column — almost always a spelling or a header that changed upstream. It warns rather than blocks because a source can legitimately stop sending a field, and the profile's own drift rules already say when it did.

**Quiet on:** Source `crm` maps `phone: Phone` and its latest delivery has a `Phone` column.

**Fires on:** Source `crm` maps `phone` to `Phone_Nbr`, but its latest delivery has no such column — `phone` will be empty for every row from this source.
