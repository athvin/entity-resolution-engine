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
email.
