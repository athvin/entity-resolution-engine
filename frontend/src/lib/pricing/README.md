# Pricing calculator

Rust calculates public prices and savings in `rust/crates/er-server/src/pricing.rs`.
The pricing page and the home page example display the published reference on
first render. Their controls request a new estimate from Rust after edits settle.

## Pricing rule: records only

Price depends **only on total records**, counted across every system a
customer connects (Salesforce and any other supported system, added
together). Never on systems, connectors, integrations, CRMs, orgs or users.

- Records are rows in the objects the customer chooses to scan (leads,
  contacts, accounts, custom objects). Activities, tasks and objects we do not
  process are not counted.
- Records are counted at signup and at renewal. In between there is a 10% soft
  buffer above the tier cap (`SOFT_BUFFER_BP`), then an upgrade prompt; any
  true-up is at renewal, never mid-term.
- Standard connectors are included; their setup is part of onboarding, which
  is free on prepaid terms. There is no sandbox exclusion: metering sums every
  dataset in an organization, test data included (claim removed 2026-12-03,
  #1519).
- Every tier has every feature and unlimited users.
- **The one exception:** integration work built for one customer's own system
  is a separate project quote. It is never in the calculator and appears only
  as "Contact us".

The calculator labels and footnotes live in
`src/components/marketing/pricing/pricing-calculator.tsx`. The page intro and
metadata use `PRICING` in `src/components/marketing/content.ts`. The FAQ content
lives in `src/components/marketing/pages/faq-content.ts`.

`tests/unit/pricing-rule.test.ts` fails if pricing by org, connector, system
or seat returns to user-facing copy or the pricing code.
Its `EXCEPTIONS` list, at the top of that file, is where a deliberate
exception goes, with the reason.

## The free plan comes first

A record count at or under `FREE_PLAN_RECORDS` returns `{ status: "free" }`.
Rust uses the same limit for the public estimate and workspace admission.
The reference grid lists Free first, at $0 for every term. The signup call to
action uses `SIGNUP_ENTRY_PATH` from `src/lib/site/routes.ts`.

## Changing a price

Edit the tier, rate or custom band in `rust/crates/er-server/src/pricing.rs`.
Run `er-server public-pricing` from the rebuilt server and write its stdout to
`frontend/src/lib/pricing/reference.json`. The backend test checks the generated
file and the worked examples. Update the expected figures for deliberate price changes.

- Money is integer cents. $4,500 is `450_000`.
- Rates are basis points. 1% is `100` and 15% support is `1_500`.

## Flags

- `SHOW_CUSTOM_ESTIMATE` (default `false`): above the largest tier, show
  "Estimated from $X per year" instead of "Contact us for pricing".
- `SHOW_COMPETITOR_COMPARISON` (default `false`): **needs legal review of
  comparative-pricing claims before it is turned on.**
- `SHOW_CENTS_WHEN_FRACTIONAL` (default `true`): show `$517.50` rather than
  rounding every amount to the nearest dollar.

## Rules worth knowing

- Tier caps are inclusive: 300,000 records is Standard, 300,001 Professional.
- A started 100K increment in a custom band counts as a whole one, and the
  estimate then rounds up to the next $250.
- Support is optional on Monthly and Yearly only; 2- and 3-year terms include
  it. The support floor applies per billing period.
- Onboarding (10% of the annual list price) is charged once, at signup, on
  Monthly only. Every upfront term, 1, 2 or 3 years, gets it free.
- "Savings vs monthly" compares cost per year against Monthly with the same
  support setting.

## Savings calculator

Rust uses the annual cost of the selected term when it returns the quote and
savings together. The initial savings assumptions come from the published
reference and visitors can replace them.

- value recovered = people × yearly cost × time lost × duplicate share × resolved
- net benefit = value recovered − DupeZero cost per year; payback rounds up
- the duplicate rate drives only the record counts shown, never the money
- `MAX_USERS` and `MAX_COST_PER_USER_CENTS` keep every product exact (below 2^53)
