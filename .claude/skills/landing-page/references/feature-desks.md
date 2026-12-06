# The feature desks

Two marketing pages carry a desk the visitor works by hand: /features/matching's
mapping desk and /features/golden-records' rule desk. Each is a pure model
(`scene/*-model.ts`) that the desk only draws and times, and a unit test that
holds every fact the desk prints to the product. Where the product's rule lives
in Rust, the model mirrors it and the test **reads the Rust source** and fails
when the two drift, the way `free-plan.test.ts` pins the free plan.

## The mapping desk (`scene/mapping-model.ts`)

What it runs, and where each piece comes from:

- **The attributes** are `ACCOUNT_CANONICAL_ATTRIBUTES`, labelled as the app
  labels them. Every one must be mapped before the accounts can be found.
- **A dropped file opens as the wizard opens it**: `suggestMapping` and
  `suggestIdColumn` fill what the headers say. They read nothing in
  accounts.csv, which is why AI help is offered, and everything in
  contacts.csv, which is why only the grain check stands in its way.
- **The record id** is judged by the wizard's own `checkIntegrity`: a repeat or
  a blank blocks it.
- **"Analyse with AI" is the source analysis** (#1614). The record key comes
  from the statistics: the product's `sampleOf` profiles the file and the model
  ports er-ai's `baseline` key rule, whose reason template and thresholds the
  test reads from `er-ai/src/source_analysis.rs`. The slot says "From the
  statistics", because that key stands with AI off. The mapping answer for
  accounts.csv is illustrative model wording, held to what the model is shown;
  for contacts.csv it is the baseline's name hints, with their own reason. The
  analysis fills only what is empty and never overwrites a person's choice.
- **The grain check** (#1612) mirrors er-server's `grain_warnings` over P015:
  measured on the desk's current mapping, as `config/validate` measures a draft
  against the latest delivery, and the person-column evidence alone when
  nothing is measured. The test reads `er-profile/src/rules/grain.rs` for
  `MIN_GRAIN_ROWS`, both ratios, the key attributes, `PERSON_COLUMNS` and the
  message, and `er-server/src/source_analysis.rs` for the fallback sentence.

What it may claim, and the inventory row each rests on:

| Claim on the desk or the page | Row in `docs/feature-inventory.md` |
|---|---|
| a contacts file in an account dataset is flagged, naming the repeating column and the person columns; it warns, never blocks | Dataset grain, checked per source |
| a repeated or blank record id stops the source | Dataset grain, checked per source (and the wizard's file check) |
| the analysis proposes the record key, the mapping and the grain fit; nothing is applied | AI source analysis |
| statistics always; the model only with the org's AI on, on its own key or on ours once we switch it on; names, fill rates and value shapes, never values | Source setup wizard with suggested mapping; AI through the public API; the deployment key's date in AI review policy |

The analysis returns a confidence for each proposal; the desk prints the reason
and no figure, as the wizard does for a mapped attribute. Do not add one.

Three things that are deliberate:

- **contacts.csv has 24 rows** because P015 measures nothing under 20 populated
  rows. The fold draws the first 8 (they interleave the companies as
  accounts.csv does) and counts all 24.
- **Contacts still fold.** The check warns rather than blocks, so "Find the
  accounts" stays enabled, and the payoff says what happened: people merged
  into the company they work at.
- **The grain strip's verdict reserves the longer of its two states** (the
  clear verdict with its checks and why, the warning's lines) at the desktop
  width and at a 360px phone, so dropping a file moves nothing below it. One
  button drops the other file, and its words change, so keyboard focus stays.

Neither file carries an email: Meridian Supply is an account, and its evidence
never rests on one.

## The rule desk (`scene/rules-model.ts`)

It ranks as `er-golden` does, over an account's keys: Meridian has a domain, no
email. A field holds a rule the visitor picked, whose chain is that rule then
trust, or a whole chain accepted from the suggestion (`Choice`), so the config
panel writes an accepted `[source_priority, recency]` exactly as suggested.

**"Suggest with AI" is er-ai's survivorship `baseline`, ported** (#1617). It
reads `DATASET_CONTESTS` and `DATASET_STATS`, illustrative statistics for the
Accounts dataset that say what Meridian's records say: the names agree once
cleaned (too few contests to suggest a name rule), and the API, the newest
record, carries the domain the other two do not share. So it suggests
`domain: [source_priority, recency]` and a trust order of Salesforce, CSV
upload, API, each with the product's own reason, which names sources by their
config names. The page's default trust ranks the API over the CSV upload for
that reason; it changes no value of the golden record. The test reads
`er-ai/src/survivorship.rs` for the thresholds, the chains and the sentences.
The desk offers no `validated` rule, and the model's `suggest` throws if the
statistics ever call for one.

The suggestion is over the draft as it is when asked, a diff accepted part by
part: the field part and the trust part each have their own Accept, and the
golden record and the config follow each. The panel draws its two parts in
every state (placeholders before asking, "no field to change" after both are
accepted), each reserving the answered height, so nothing moves.

| Claim on the desk or the page | Row in `docs/feature-inventory.md` |
|---|---|
| asks which rule should win each field and which source to trust most, from how full, valid and consistent each source's values are, with a reason in numbers, beside the current rules, accepted one part at a time; the golden record shows what it does before anything is published | Suggested golden-record rules; Preview golden-record rules |
| a suggestion only, nothing published; the model sees statistics, never values, and only with the org's AI on, on its own key or on ours once we switch it on; otherwise the statistics alone | Suggested golden-record rules; AI through the public API; the deployment key's date in AI review policy |
| `POST …/survivorship/suggest` is a public operation | AI through the public API (and `openapi.public.json`, which the test reads) |
