---
name: frontend-design-system
description: Explains this repo's design language and token system — the Tailwind v4 CSS-first tokens in `globals.css` and the two deliberate WCAG deviations from stock shadcn, the closed colour set of one brand accent and three state tokens and the rule that a state colour always rides on a glyph, side, sign or label, the thin shadcn primitive set and the rule that a missing primitive is added through the CLI, the 44px touch target, and the copy voice for labels, empty states and failure text. Use when building or restyling a component or page, choosing a token, adding a primitive, signalling state, writing interface copy, or when the ESLint palette rule rejects a class. Supersedes any generic frontend-design skill's palette and aesthetic-risk guidance. For dense data surfaces, tables and charts see frontend-data-ui; for the marketing surface see landing-page; for the browser/server line see frontend-bff; for test tiers and the axe gate see frontend-testing.
---

# The design language

The product sells data quality, and the app has to feel as considered as the
marketing site a client saw first. Its defining property since the owner's
decision of 2026-11-29, which replaced "black and white, period":

> **One accent, three states, nothing else.** The logo blue for action, focus,
> selection and links; positive, caution and negative for state. Neutrals stay
> chroma-0. No categorical palette, no tinted cards, no gradients, no second
> accent. ([references/frontend-design.md](references/frontend-design.md) §3.3)

The set is closed and it is **ESLint-enforced**: a raw Tailwind palette utility
is rejected, because while nothing enforced the old rule component files
drifted into emerald, red and amber, each picking its own shade. Colour reaches
a component only through a semantic token.

The marketing site keeps its own additions on top (the audit film's accents,
third-party source colours), scoped in `story.css`. See `landing-page`. That
look also reaches the front door — `/login` with Google sign-in on, `/welcome`,
`/join` and the tour intro card — through `.marketing-site`, and stops there:
in-app coachmarks and every other app screen stay on the closed set above.

## Restraint is still the brief

A generic design skill will ask for a palette of named hex values, a hero
treatment with a gradient accent, and deliberate aesthetic risk. **Those do not
apply here.** The palette is already chosen and it is four colours. What those
skills say about the quality floor — responsive to mobile, visible keyboard
focus, reduced motion respected — does apply, and so does their writing
guidance.

Concretely, this skill **supersedes the `frontend-design` skill** on palette and
aesthetic risk. If a session has both loaded, `frontend-design`'s instruction to
pick 4–6 named hex values is the claim to discard; everything it says about the
quality floor stands. The supersession works because this is a root skill and
loads first, but load order only decides anything if the conflict is named — so
it is named here, not only in `CLAUDE.md`. `scripts/skills-check.sh overrides`
fails if this paragraph loses the name.

The practical consequence: most decisions on this product are still type scale,
weight, surface planes and spacing rhythm. Colour is spent where it tells the
reader something: what to press, and what state a thing is in.

## Tokens: Tailwind v4, CSS-first, no config file

There is **no `tailwind.config`**. `frontend/src/app/globals.css` is the whole
system, in four parts and in this order:

| Part | Does |
|---|---|
| `@custom-variant dark (&:is(.dark *))` | class-based dark mode, driven by `next-themes` |
| `:root { … }` | the token values, in `oklch`: chroma-0 neutrals, plus `--destructive` and the brand and state families |
| `.dark { … }` | the same token names at inverted lightness |
| `@theme inline { --color-*: var(--*) }` | lifts each token into Tailwind's utility namespace, so `--muted-foreground` becomes `text-muted-foreground` |

So a new token is **two** additions (`:root` and `.dark`) plus a third in
`@theme inline`, or it exists as a variable that no utility can reach. Radii
derive from `--radius` by `calc()`; `--font-sans` and `--font-mono` are system
stacks and **no webfont is installed** — do not add `next/font` without
deciding that separately.

Token names, values and both themes:
[references/tokens-and-primitives.md](references/tokens-and-primitives.md).

## Two tokens deviate from stock shadcn, and both are accessibility fixes

Each carries its reasoning inline in `globals.css`. Neither is a preference, so
neither should be "corrected" back toward upstream:

- **`--muted-foreground` is `oklch(0.5 0 0)`, not shadcn's 0.556** — muted text
  has to clear WCAG AA (4.5:1) even on the 0.97 surfaces, which is where it
  actually appears (`bg-muted` kbd chips, `bg-accent` cursor rows).
- **`--destructive` is red-700, not shadcn's red-600** — it has to clear AA both
  as small text on its own 10% tint and under white text on a filled button.

`--destructive` is for destructive affordances, not for "bad state". A failed
job is not destructive: it takes `--negative`.

**Never put an opacity modifier on a text token.** `text-muted-foreground/70`
takes a value tuned to exactly 4.6:1 and pushes it under the floor, which axe
reports as `color-contrast` at `serious` and the a11y gate fails on. Opacity
modifiers on borders and backgrounds are fine, and `bg-foreground/70` is used
deliberately.

## Colour: which token, and what it must ride on

Each family has an ink and a `-subtle` ground. The ink is for text, glyphs, bars
and borders; the ground sits behind that ink in a chip or a banner. Every ink
clears AA on the page, a card, `--muted` and its own ground, in both themes;
the measured ratios are in the comment beside the tokens in `globals.css`. The
opacity rule above covers the state inks too.

| Token family | Means | Use it for | Never for |
|---|---|---|---|
| `brand`, `brand-ink`, `brand-subtle` | this is the action, or where you are | the primary button, links, focus rings, the selected row or nav item, a running step | decoration, headings, a state |
| `positive` | joined, succeeded, supports the match | a finished run, a group that joined on its own, an evidence bar on the "for" side | "good" numbers in general |
| `caution` | a person is needed, or a warning | the review band, a thin field, finished with warnings | anything merely unusual |
| `negative` | failed, or argues against | a failed run with its reason, an evidence bar on the "against" side | destructive buttons (`destructive`) |

`--brand` itself sits at the AA edge on white, so it is for marks, bars and
focus light. Text and filled controls take `brand-ink`.

**A state colour never carries meaning alone.** It is added on top of a channel
that already says the same thing, so the interface reads identically without
hue. These channels were built while the app was grayscale and they stay:

| To signal | The channel that carries it | Colour then adds |
|---|---|---|
| polarity (supports / argues against) | sign, and **side of a centre axis** | `positive` on one side, `negative` on the other |
| run or step state | the glyph: hollow, dot, check, heavy cross | the matching state token |
| a band (stays apart / you decide / joins) | position on the scale, and the label | `negative`, `caution`, `positive` |
| failure | weight, an explicit label, and the plain-language reason | `negative` |
| the single strongest object | **inversion** — `bg-foreground text-background`, as the golden-record card | nothing; it stays neutral |
| importance, primacy | type scale and weight | nothing |
| grouping, structure | the surface planes and hairline rules | nothing; no tinted cards |
| magnitude | bar length, `tabular-nums`, a monospace column | nothing; no heat scale |

The waterfall chart is the worked example: `src/components/review/waterfall-chart.tsx`
carries a bar left or right of a centre axis and prints a signed number.

The ESLint rule matches the **string literal and template element**, not the JSX
attribute — deliberately, so a palette class hidden inside `cn()`, a `cva`
variant or a helper does not evade it. Its message names the tokens to use.

### Three ways colour gets in that the rule cannot see

The gate matches Tailwind palette *utilities*. Colour that arrives by any other
route is invisible to it, so these need checking by eye:

- **Browser-default form controls.** A bare `<input type="checkbox">` or
  `type="range"` renders in the user agent's accent colour, which is not the
  brand blue. Every such control needs an explicit `accent-*` utility (or
  `appearance-none` plus explicit styling).
- **Anything with its own palette**: an embedded SVG with hardcoded `fill`, an
  inline `style`, a canvas, a third-party widget, a favicon. The standing case
  is the API reference. Every stock OpenAPI viewer colour-codes HTTP methods,
  so `/docs/api` renders in-house instead (owner decision, #867). A read is
  plain, a write is heavier, and a delete is outlined.
- **A new chroma-bearing token.** A value added to `globals.css` outside the
  four families is a palette the rule will let through, because every consumer
  uses a legitimate semantic class name. The generated token reference shows
  both themes' raw values for exactly this reason.

The visual baselines are the backstop, and they are only a backstop if they are
current — a stale baseline keeps asserting the design it was captured from.

## Primitives are added through the CLI, never hand-rolled

`src/components/ui/` holds a deliberately thin set — far fewer than stock
shadcn, because only what is used is installed. Some of the files there are
bespoke to this repo rather than shadcn primitives; the generated list in the
reference shows which are installed.

When a needed primitive is missing, the answer is `pnpm dlx shadcn@latest add
<name>`, which reads `frontend/components.json` (new-york, zinc base, lucide
icons, `rsc: true`, `cssVariables: true`) and writes into `src/components/ui/`.
Stock new-york components use semantic tokens rather than palette utilities, so
they pass the ESLint rule as generated.

Two things to weigh before adding one, because each is a real cost: a Radix add
is a new dependency and therefore a lockfile change that must clear the
`pnpm audit` and licence gates, and some primitives have a zero-JS native
equivalent that is already keyboard- and screen-reader-correct — `<details>` /
`<summary>` instead of an accordion, for instance. Prefer the native element on
surfaces that must work before hydration.

`Button` is the one primitive worth knowing in detail: it has `asChild` via Radix
`Slot` (so `<Button asChild><Link …/></Button>` is the link-styled-as-button
pattern), and its **default size carries a 44px touch target** (`h-11 … lg:h-9`)
because mobile is a first-class target, not a fallback. `size="sm"` drops below
44px — use it only where the surface is desktop-only.

The installed primitive list:
[references/tokens-and-primitives.md](references/tokens-and-primitives.md).

## The house primitives every screen is built on

Reach for these before writing the markup again. Each exists because the same
thing was being written slightly differently on every screen.

| Need | Use | The rule it carries |
|---|---|---|
| the top of a screen | `PageHeader` (`ui/page-header.tsx`) | title, a one-line purpose, `tabs` under the title, `actions` on the right. The eyebrow is for a fact about the screen right now, never a restatement of the title. It sets no outer margin |
| a state | `StatusChip` (`ui/status-chip.tsx`) | glyph, word and colour together. The label is required and each tone has its own glyph, so the colour is the redundant channel |
| a job's state | `JobStateChip` (same file) | keeps the server's own word; failed takes `negative`, never `destructive` |
| when something happened | `relativeTime(iso, now)` (`lib/format.ts`) | "4 minutes ago", "yesterday", "23 Sep". `now` is passed in, so it is pure. Keep the exact value in a `title` or `<time dateTime>` |
| an identifier in a row | `shortId(id)` (`lib/format.ts`) | the tail of a ULID, where two from one afternoon differ. The full id stays one step away |
| an attribute's name | `attributeLabel(key)` (`lib/domain/attributes.ts`) | `phone_e164` reads "Phone". An unknown key is made readable, never given an invented meaning |
| a value in a cell | `attributeValue(kind, value, now)` (`lib/format.ts`) with `attributeKind(key)` | a flag reads "yes" or "no", a timestamp reads as a relative time, a birth date is left alone, and anything unrecognised is returned untouched |
| why a golden value won | `survivorshipPhrase(rule)` (`lib/domain/config.ts`) | "the source you trust most", in the marketing site's words. `null` for an unknown rule: show the rule's name and invent nothing |
| names for rows that carry only keys | `useRecordNames` (`lib/query/reviews.ts`), `pairTitle` (`lib/domain/record-names.ts`) | the records endpoint answers 50 keys per request and drops the rest silently, so the lookup is chunked. The name line is always in the row, empty until it lands: no skeleton, no shift |
| the clock for `relativeTime` | `useNow()` (`lib/use-now.ts`) | read once at mount and held, so a list ages all its rows against one instant |
| what a job is called | `jobKindLabel(kind)` (`lib/domain/run-kinds.ts`) | the label the "Run now" menu uses, so a run has one name where it is started and where it is watched. The raw kind stays in a `title`; an unknown kind is made readable, never renamed |
| a writeback status | `writebackTone(status)` (`writeback/writeback-content.tsx`) with `StatusChip` | the chip prints the server's own word. A status the mapping has not met stays neutral |
| sign in, invite, reset | `AuthFrame` (`shell/auth-frame.tsx`) | the form beside the marketing site's words and its golden record from `lg`; the form alone below it |
| the front door: /login with Google on, /welcome, /join | `FrontDoorFrame` (`auth/front-door/front-door-frame.tsx`) | inside `.marketing-site`; the scene column from `lg`, a compact band or nothing below it; one DOM at every width |

A name, a relative time and a plain label come before an identifier, a
timestamp and a column name. The raw value is never removed, only moved one
step away.

**A test that finds a row must not find it by its text.** A row's text now
changes when its names land, under a cursor that has not moved. Identify a row
by its `data-testid`; `triage.spec.ts` raced exactly this until it did.

## Motion explains a state change, or it does not ship

Motion rules, the reduced-motion contract, and the two traps that make
JS-driven animation behave differently from CSS here:
[references/motion.md](references/motion.md).

Read that reference before animating anything. The short version: the
`prefers-reduced-motion` block in `globals.css` clamps **CSS** durations only,
and `motion/react` is not covered by it.

## Words are design content

Copy carries as much of the interface as spacing does, and inconsistency in it
reads as carelessness about the data.

- **Name the action, not the mechanism.** "Save changes", not "Submit". The verb
  on the button is the verb in the toast: "Publish" → "Published".
- **Empty is an invitation.** The house shape is `No X yet — <next action>`:
  "No golden records yet — run an import first." Not "No data available."
- **Failure says what happened and what to do.** Errors do not apologise and are
  never vague. A 404 on a resource that may not exist yet is an empty state, not
  an error.
- **State is honest.** staged / applied / reconciled, queued / running /
  retrying — rendered as the thing they are, never flattened into a boolean.
- **Explain, don't gate.** Every score and tier label is expandable to plain
  language: "0.93 — just below your auto-merge threshold of 0.95; that's why
  it's asking you." A bare number with no path to its meaning is a defect.

The checkable rule set behind all of this — focus states, forms, images,
keyboard behaviour — is vendored at
[references/web-interface-guidelines.md](references/web-interface-guidelines.md).
Run a page against it before calling the work done.

## Common workflows

**A state needs to stand out.** Pick its channel from the table above first,
then add the state token on top. If nothing in that table fits, the state
probably needs a label rather than a visual treatment.

**Adding a token.** Add it to `:root`, to `.dark`, and to `@theme inline`.
A neutral keeps chroma 0; a colour belongs to one of the four families, or it
is a new palette to ask the owner about. Then re-run `make skills-check`, because the token reference is
generated and will otherwise be stale.

**A primitive is missing.** `pnpm dlx shadcn@latest add <name>`. Check first
whether a native element does the job with no dependency.

**The palette rule rejected a class.** Read the message — it names the
tokens to use. Do not reach for an inline `style`, a one-off CSS variable
or an eslint-disable; those defeat the gate without changing the design.

**Writing a label, empty state or error.** Match the voice above. If the copy
needs a count or a threshold, show the number *and* its meaning.
