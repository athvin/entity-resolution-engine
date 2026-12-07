# Frontend Design — the standalone cloud UI

Status: research + product design, pre-implementation. Companion to `.claude/skills/er-server-control-plane/references/backend-design.md`
(the control plane and engine it sits on); this document does not repeat that design, it
references it. No code here — this is the "what we build and why" document, and the bar for
"ready to go to market" is defined at the end (§9).

---

## Contents

- [1. Positioning & thesis](#1-positioning--thesis)
- [2. Personas & access model](#2-personas--access-model)
- [3. Information architecture & navigation](#3-information-architecture--navigation)
- [4. The two-plane data rule](#4-the-two-plane-data-rule)
- [5. Core screens & flows](#5-core-screens--flows)
- [6. Cloudingo parity & differentiation matrix](#6-cloudingo-parity--differentiation-matrix)
- [7. Backend gaps the UI requires (the next backend milestone, prioritized)](#7-backend-gaps-the-ui-requires-the-next-backend-milestone-prioritized)
- [8. Stack recommendation](#8-stack-recommendation)
- [9. Phased build plan & go-to-market readiness](#9-phased-build-plan--go-to-market-readiness)

## 1. Positioning & thesis

We are attacking **Cloudingo** (Symphonic Source): a Salesforce-only dedupe SaaS. Its
pricing tiers, feature depth and limitations are documented in
research-cloudingo.md — the short version is that it is genuinely
deep (see §6) but structurally weak in five places its own reviewers name:

1. **Salesforce-jailed** — one org per subscription; Marketo (leads only) is the sole other connector.
2. **No real prevention** — records are created dirty and swept post-hoc; the prevention API is Enterprise-only with a tiny daily budget.
3. **No ML, no explainability** — hand-composed string-matching styles, no per-pair confidence, no "why are these the same person."
4. **Dated, dense UI** — "a lot going on," no embedded help, slow at volume, mass merge capped at one page at a time.
5. **Sales-team frictions** — email-your-rep to enable features, weekly-only dashboards, short undo retention, annual-only contracts.

Our engine already out-guns their matching core: probabilistic (Fellegi–Sunter) scoring with
per-pair `match_probability` and a full evidence waterfall, config-versioned thresholds,
event-sourced entity history, deterministic reproducibility, and multi-source ingestion by
design. What does not exist yet is the **experience** — the thing this document designs.

**The thesis:** build a standalone cloud UI so fast, legible, and pleasant that data people
*choose* to live in it — not a bolted-on admin panel inside someone else's CRM. Every flow
Cloudingo makes a wizard-of-many-screens, we make a keyboard-first, explain-as-you-go
experience. The Salesforce integration comes later; once these flows work standalone, the
Salesforce phase is a connector + writeback problem, not a product problem.

**Deliberate non-goals for this phase:** no CRM vocabulary (no "Leads/Contacts/Accounts"
framing — sources are sources, entities are entities); no billing/payments surface (Stripe is
the eventual answer, explicitly out of scope now). SSO/OIDC is **in** scope — §2.4
specifies "Sign in with Salesforce / Google / Microsoft" layered on the existing
session machinery, with password login retained alongside.

---

## 2. Personas & access model

### 2.1 Personas

| Persona | Maps to API role | What they do in the UI |
|---|---|---|
| **Viewer** | `viewer` | Browses golden records, duplicates, runs, metrics. Read-only everywhere. |
| **Steward** | `steward` | The daily driver: works the review queue, merges/unmerges, imports files, submits runs. |
| **Tenant Admin** | `admin` | Everything a steward does, plus config publishing, schedules, webhooks, and (new) member management for their org. |
| **Super Admin** | `operator` | Platform staff. Sees all tenants, provisions/suspends/purges them, impersonates any tenant view, watches the global job queue and audit feed. |

These map one-to-one onto the roles already enforced by the server (`viewer < steward <
admin < operator`, ranked server-side in `er-server`'s `guard` — the Python
`server/src/erserver/auth.py` that originally held the ranking is gone), so the UI invents no new
permission model — it renders the one that exists.

### 2.2 The minimal identity layer (new, control plane)

Today the server has **no humans**: auth is org-scoped API keys plus one static operator
token, and every audit row's actor is `key:<ulid>` or the literal `operator`. The UI needs
people. Per the locked decision, we keep this deliberately basic:

- **`users`** — email, password hash, display name, `is_super_admin` flag. (The control-plane
  inventory in backend-design §7 already names a `users` table; it was never built.)
- **`org_members`** — user ↔ org ↔ role (`viewer|steward|admin`). A user can belong to
  several orgs; the UI gets an org switcher for them.
- **Sessions** — ordinary secure cookie sessions issued by the web tier. The web backend
  (BFF, §4.3) holds the org API keys / operator token server-side and translates a session +
  membership into the right bearer credential per request. Browser JavaScript never sees an
  `erk_` key or the operator token.
- **Attribution** — the BFF forwards the acting user into audit context so `audit_log.actor`,
  `assertions.created_by`, and `review_queue.resolved_by` can finally answer "who merged
  this" with a person, not a raw key id. This is a small backend change (an actor override the
  operator/BFF is allowed to assert) and is on the gap list (§7).

Password reset and MFA remain consciously deferred. SSO no longer is — §2.4 specifies it —
and the original bet held: one nullable column on `users` plus a new `identities` table are
the only schema it needs, and the session layer survives byte-for-byte.

### 2.3 Impersonation — "View as tenant"

The user-facing requirement: a super admin can rotate between tenants and see the app
exactly as that tenant sees it.

- **Backend primitive already exists**: the operator principal short-circuits all org scoping
  (`auth.py`), so an operator credential can call any tenant's endpoints today. Impersonation
  is therefore a UX + audit design, not a new auth mechanism.
- **Entering**: from the super-admin console or the ⌘K palette ("View as ⟨tenant⟩ …"), pick a
  tenant and a role to view as (default: admin). The app re-renders as that tenant with that
  role's permissions — same nav, same screens, same data the tenant would see.
- **While impersonating**: a persistent, unmissable banner ("Viewing acme as tenant admin —
  exit") pinned across every page. The role is *actually enforced* in the UI (viewing as
  viewer really hides steward actions) so support can reproduce what a user reports.
- **Audit**: every mutation made while impersonating is stamped with both identities —
  effectively "⟨super-admin user⟩ acting as ⟨org⟩" — in `audit_log`. Impersonation session
  start/stop are themselves audited events.
- **Safety rails**: impersonation sessions expire on their own (short TTL), and destructive
  actions (retract assertion, cancel job, publish config) get an extra "you are impersonating"
  confirm step.

### 2.4 SSO — "Sign in with Salesforce / Google / Microsoft" (decided 2026-10-02)

SSO against the three IdPs our buyers already live in —
Salesforce, Google, Microsoft — is the MVP login (§1, in scope), with password login retained alongside.
The mechanism was chosen against the repository as it exists and provider behaviour verified
October 2026.

**Decision: direct OIDC in the BFF via `openid-client` v6. No broker. The session layer
survives untouched.** SSO replaces only the *credential verification* step of §2.2 —
everything downstream (`createSession`, the `er_session` cookie, memberships, impersonation,
audit attribution) is unchanged, which was §2.2's design bet and it held. Why not the
alternatives: Cognito's federated free tier is 50 MAU and its DX is notorious; Auth0 starts
~$150/mo; Clerk replaces the session layer we already have; and every broker adds a
subprocessor to the compliance inventory for work this codebase has already done. Auth.js /
next-auth is ruled out on status, not taste — v5 never left beta and entered maintenance
mode in September 2025 — while `openid-client` (panva) is actively maintained and is
precisely the "run the OAuth dance, mint your own session" shape needed. The named
enterprise path: when a deal demands SAML/SCIM, that is WorkOS ($125/connection/mo) bolted
on beside this, not a rebuild.

**The flow** (authorization code + PKCE, per provider):

```
/api/auth/sso/{provider}/start      sets a short-lived httpOnly cookie {state, nonce,
                                    PKCE verifier, next, invite_token?} → redirect to IdP
/api/auth/sso/{provider}/callback   exchanges the code (openid-client), checks nonce,
                                    looks up identities(provider, subject)
                                    → createSession(user.id) → er_session, as today
```

`PUBLIC_PATHS` in `proxy.ts` gains exactly one entry — `/api/auth/sso` — whose prefix
matching covers both routes.

**Schema (as built, #1398 — migrations `0009` generated from `schema.ts`, `0010` the
backfill).** `erweb.identities` — `id`, `user_id` (FK, cascade), `provider` (`google` only
today), `subject`, `email_at_link`, `hd_at_link` (Google's `hd`; NULL for a consumer
account), `created_at`, `last_login_at`; unique `(provider, subject)`, indexed on `user_id`;
a user can hold several. On `users`: `password_hash` is nullable, and a null hash is
indistinguishable from a wrong password at login (same 401, and the same single argon2
verification, against a decoy hash); reset mints no token for it and still answers 202; a
password change is refused. `super_admin_source` (`manual` | `google_domain`, nullable)
records *why* someone is a super admin, so the automatic staff grant (#1401) can be revoked
automatically without ever touching a hand-made one — every super admin that predates it was
backfilled `manual`, and NULL reads as `manual`. `terms_accepted_at` is set by self-serve
signup (#1402). Nothing else in §2.2 moves.

**Subject keying is the security-critical part** — never email:

| Provider | `subject` | Why |
|---|---|---|
| Google | `sub` | Stable and documented |
| Microsoft | `tid:oid` | The `email` claim is mutable and enabled the nOAuth account-takeover class; Microsoft's guidance is to key on oid+tid. `xms_edov` serves as a verified-domain signal for linking UX |
| Salesforce | `organization_id:user_id` | Salesforce user IDs are unique only *per org*; the id_token `sub` is an identity URL containing both |

> **Amended 2026-11-28 by the owner (epic #1396).** Google is the only provider being built.
> Auto-provisioning **is** now allowed, for one case: a verified Google account with no
> identity, no invite and no password account becomes the founder of a new self-serve
> workspace (#1402). A member is recognised by an invite link **or** by a verified email
> matching a **pending invite** — never by matching an existing account, so the
> no-auto-linking rule below stands unchanged. Staff is a verified Google account whose `hd`
> claim and email domain are both `dupezero.com` (#1401): granted only to a password-less
> account, re-checked on every Google sign-in, and ridden on a 12-hour absolute session — see
> the security skill's `authn-session.md`. The first-sign-in router (#1400)
> applies these in a fixed order. Where the list below says "no auto-provisioning", read it
> through this amendment.

**Linking rule — the invite is the authorization; SSO is only authentication.** The product
is invite-only (§2.2: the user row is created at invite accept), and that makes the classic
hard problem trivial:

- An SSO login with no matching `identities` row and no invite token in flight is rejected
  with an "ask your admin for an invite" screen. No auto-provisioning.
- **No auto-linking by email match at login, ever.** That is the account-takeover vector,
  and neither Microsoft nor Salesforce email claims are trustworthy for it.
- Identity rows are created exactly two ways: accepting an invite via "Continue with …"
  (the invite token rides in `state`; the callback creates user + identity + membership and
  never sets a password), or a signed-in user linking a provider from their settings page.
- Password accept stays as the fallback — both paths coexist at MVP. MFA is delegated to
  the IdP for SSO users; "SSO required" becomes a per-org policy later, and the natural
  enterprise-tier knob.

**Provider realities, verified October 2026:**

- **Salesforce — the one with a landmine.** Since September 2025, Salesforce blocks new
  users of "uninstalled" Connected Apps: every customer org's admin must install/approve
  ours before "Log in with Salesforce" works for their users. Acceptable here — B2B,
  invite-only, and the same admin later approves the backend-design §10 data connector —
  but it belongs in onboarding copy, not a support ticket. One Connected App serves both
  login and the future connector: register `openid email profile api refresh_token`,
  request only `openid email profile` at login (scope subsets are explicitly allowed), and
  add `api refresh_token` by incremental consent when the connector lands. MVP scopes to
  production orgs (`login.salesforce.com`); sandbox login (`test.salesforce.com`) is a
  later flag.
- **Microsoft.** One registration: `signInAudience: AzureADandPersonalMicrosoftAccount`,
  the `/common` endpoint, v2 tokens — Outlook.com personal accounts and Entra work accounts
  in one flow.
- **Google.** Plain OIDC; the operational note is consent-screen/branding verification
  before production, which has review lead time.
- **No provider allows wildcard redirect URIs** in our configuration (Google exact-match;
  Entra forbids wildcards when personal accounts are enabled; Salesforce exact list).
  Per-developer environments at `alice.dev.<domain>` therefore register their hostnames
  explicitly — limits are generous (100 URIs at Entra, 2,000 cumulative characters at
  Salesforce) — and dev's seeded password login remains the inner loop. The internal dev
  ALB (infrastructure.md §4.1) breaks none of this: the IdP never calls the app — the
  browser carries the authorization code, and the token exchange is outbound.

**Infra touchpoints** (details in infrastructure.md): three client-ID/secret pairs per
environment join the existing `er/{env}/{ns}/erweb` secret, and the SSO routes join the
prod WAF rate-rule list (§4.1 there).

**Fixed alongside:** `resetLink()` emits `/reset/{token}` links but no `/reset` page
exists — the password-reset email flow is dangling today and ships with this work.

**What this deliberately does not touch: erserver.** Machine auth stays org-scoped `erk_`
keys, the operator token stays, the BFF still translates session + membership into bearer
credentials (§2.2), and backend-design §9's principle — membership and role resolved from
the control plane, never trusted from token claims — is satisfied by construction, because
no IdP token ever crosses the BFF boundary.

---

## 3. Information architecture & navigation

### 3.1 The shell

A single app shell: slim left nav, org switcher + user menu at the bottom, global search /
command palette at the top. Everything is tenant-scoped except the super-admin area, which
is a separate nav section visible only to super admins.

Left nav (tenant space):

1. **Dashboard** — health, metrics, trends.
2. **Records** — golden records browser + entity detail.
3. **Duplicates** — auto-merged groups and mergeable candidates.
4. **Reviews** — the gray-band human-decision queue (the steward's inbox).
5. **Sources** — configured sources, import history, the new-source wizard.
6. **Runs** — jobs, schedules, live progress, run history.
7. **Campaigns** — saved segments and their scheduled deliveries.
8. **Assistant** — the "talk with your data" chat.
9. **Settings** — config studio, members, API keys, webhooks.

Super-admin section: **Tenants**, **Global queue**, **Audit**.

### 3.2 ⌘K / Ctrl+K command palette — the spine of the app

Per the locked decision, this is a first-class feature, not garnish. One keystroke opens a
hot search that resolves, ranked, across:

- **Pages** ("reviews", "settings → webhooks", "runs").
- **Golden records** by name/email (backed by the existing search on the golden-records
  endpoint; richer full-text search is a later backend upgrade).
- **Runs and jobs** by id or recency ("last failed run").
- **Tenants** (super admin only) — typing a tenant name offers "Open", "View as", "Provision
  status".
- **Actions** — verb-first commands with the same permission gating as the buttons they
  mirror: "Start incremental run", "Import file to ⟨source⟩", "Publish draft config",
  "Resolve next review".

Every screen is reachable in ≤2 keystrokes + enter. This single feature is the sharpest
possible contrast with Cloudingo's most-cited complaint ("a lot going on", deep menu trees).

### 3.3 Design language

- **Fast above all.** Skeleton loading everywhere; virtualized tables for anything that can
  exceed a few hundred rows; optimistic UI on control-plane writes only (never on lake
  mutations — those are jobs and the UI says so honestly, see §4).
- **Beautiful and calm.** A real design system (dark/light), generous whitespace, motion used
  to explain state changes (a merged pair visually collapsing into one entity) rather than to
  decorate.
- **One accent, three states, nothing else.** (Owner decision, 2026-11-29, replacing
  "Black and white, period." now that the app goes in front of clients.) The app carries the
  logo's blue as its single accent, for action, focus, selection and links, and three state
  colours: positive (joined, succeeded, supports the match), caution (needs a person, a
  warning) and negative (failed, argues against). The neutrals stay chroma-0. There is no
  categorical palette, no tinted cards, no gradients and no second accent; hierarchy still
  comes from type scale, weight, spacing and motion.
  - **A state colour never carries meaning alone.** It rides on the glyph, side of an axis,
    sign or label that already says it, so the interface reads the same without hue.
  - **Colour arrives only through the semantic tokens** in `globals.css`. A raw palette
    utility is rejected by ESLint.
  - **The app speaks the marketing site's language**: the golden-record card, source record
    cards, evidence bars, mono eyebrow labels and the "from Salesforce, the source you trust
    most" provenance sentence are shared objects, and a person's name, a relative time and a
    plain field label come before an identifier.
  - **Exceptions, each scoped and none in `globals.css`.** The marketing site's own
    additions (the audit film's flag red and corrected green, third-party source colours)
    live in `story.css` under `.marketing-site`. **The front door** (owner, 2026-11-28, epic
    #1396 / #1403) carries that look one step further, to exactly `/login` while Google
    sign-in is on, `/welcome`, `/join` and the tour intro card (#1404): those pages render
    inside `.marketing-site` and tell the Meridian story onward. In-app coachmarks (#1405)
    and every other app surface keep this section's closed set.
- **Explain, don't gate.** Where Cloudingo has no embedded help, every score, tier label, and
  state chip in our UI is hoverable/expandable to a plain-language explanation ("0.93 — just
  below your auto-merge threshold of 0.95; that's why it's asking you").
- **Honest state.** The backend has precise semantics (staged vs applied vs reconciled;
  queued vs running vs retrying). The UI renders those truthfully with human labels instead
  of flattening them into fake booleans.

### 3.4 The marketing surface

The public landing page is a `(marketing)` route group inside the same Next app,
statically prerendered (`export const dynamic = "force-static"`). It is **not** a separate
project and **not** `output: 'export'` — the app serves the BFF and needs a server, and a
second project would mean a second copy of the token system, a second gate, a second
audit/licence allowlist and a hosting target that does not exist.

**It inherits §3.3 in full.** The ESLint palette rule is repo-wide under `frontend/`, and
exempting marketing would mean either a second config block (which also exempts those paths
from the other rules in that array) or hue-bearing variables in the token file every app
component reads. Both cost more than they buy. The positive case is stronger anyway: in a
category of indigo-gradient dashboards the grayscale *is* the differentiator, and a landing
page that opens on a gradient before handing the visitor a black-and-white app has said the
product is less confident than its marketing.

So hero interest comes from a 6–8× type-scale ratio, weight contrast inside a single line,
`bg-foreground text-background` inversion spent **once per viewport** on the primary CTA, the
three surface planes, and one honest product image — two near-duplicate records resolving
into a golden record with the evidence that produced it, built from the same hand-rolled
DOM/CSS vocabulary as the real evidence waterfall.

Two structural notes worth knowing before editing it. `/` is the landing page, so the
signed-in dispatcher moved to `/app`; because `/app` is deliberately absent from the proxy's
`PUBLIC_PATHS`, one CTA is correct for both signed-in and signed-out visitors with no session
read and therefore no client JavaScript. And the canonical origin is a hardcoded constant
rather than an environment variable — a canonical URL is one value for the whole internet by
definition, `next build` runs with no runtime environment, and one image serves every
per-developer hostname.

**Not yet reachable from the internet.** The ALB is `scheme: internal` and the Cloudflare
records are DNS-only, so the surface is complete and fully tested but unpublished until the
production edge topology is decided (§4.1 and `.claude/skills/infra-platform/references/infrastructure.md`). Whether marketing
lives at the apex with the portal at `app.` — which would need host-based routing in
`src/proxy.ts` — or both share one hostname is the open question.

---

## 4. The two-plane data rule

The locked architectural requirement: **quick, whippy admin/config interactions ride the
control-plane Postgres; serious data processing goes through DuckLake.** The UI is built so
this rule is structural, not aspirational.

### 4.1 Plane assignment per surface

| Surface | Plane | How |
|---|---|---|
| Login, sessions, members, org switcher | Postgres (control plane) | New identity tables, §2.2 |
| Tenant list, org state, provisioning | Postgres | `orgs` + provision job status |
| Job submit / list / detail / cancel / resume | Postgres | Existing `/jobs` routes; progress via `jobs.progress` |
| Schedules CRUD | Postgres | Existing `/schedules` routes |
| Config versions, drafts, publish, diff | Postgres | Existing `/config` routes (`config_versions` table) |
| Review resolutions, assertions | Postgres write path → lake via steward/correction machinery | Existing `/reviews`, `/assertions` routes; staged-action queue |
| Audit feed | Postgres | `audit_log` (read route is a gap, §7) |
| Golden records, entity detail, lineage, events | **DuckLake** | Existing snapshot-pinned read API (`/golden-records`, `readapi`) |
| Duplicates, match evidence, pair browse | **DuckLake** | `/duplicates` today; `match_scores` read model is a gap |
| Metrics, run counters, quality trends | **DuckLake** (`runs`, `run_stages`) surfaced through `/metrics`, `/runs` | |
| Any bulk mutation of entity data | **DuckLake via jobs only** | The UI never writes the lake directly — it enqueues `run_all_*` / `correct` jobs |

### 4.2 Consequences the UI embraces

- **Reads are snapshot-pinned.** The read API pins a DuckLake snapshot and returns cursors
  that carry it, so paging a 500k-row grid never tears mid-scroll. The UI shows the snapshot
  moment subtly ("data as of 14:32; refresh") instead of pretending the lake is live.
- **Writes to data are asynchronous, and the UI says so.** A merge decision is instant in
  Postgres (the assertion row) but takes effect at the next reconcile. The UI's state chips
  mirror the backend truth: *staged — queued behind the current run*, *applied — reflects
  after next reconcile*, *reconciled*. (The raw API field `pending_until_next_reconcile` is
  semantically inverted for naive rendering; the UI maps it to these labels rather than
  showing it as a "done" boolean.)
- **Polling first, streaming later.** The dispatcher already samples runner stage lines every
  0.5s into `jobs.progress`; the UI polls job detail at 1–2s while a run is active. SSE is a
  named later upgrade (backend-design §14: "SSE later; polling first") that changes no screen
  design, only transport.

### 4.3 The BFF (backend-for-frontend) tier

A thin web backend owned by the frontend project that: holds sessions and secrets (org keys,
operator token) server-side; translates session + membership → the right bearer credential;
adds the CORS-free same-origin boundary (the API currently has **no CORS middleware** — the
BFF makes that a non-issue); hosts the AI assistant's tool-call loop (§5.8) so model keys
never reach the browser. It contains no business logic — every capability it exposes is a
pass-through to an erserver route, which keeps the API the single source of truth for the
later Salesforce client too.

---

## 5. Core screens & flows

Each screen below lists **Backed by** (endpoints/tables that exist today) and **Needs**
(gaps, cross-referenced to §7).

### 5.1 Dashboard

The first thing a tenant sees; it must beat Cloudingo's weekly-refresh dashboard just by
being *live*.

- Headline tiles: total records, entities, duplicate groups, records inside duplicate
  groups, open reviews — straight from the metrics endpoint.
- **Data-quality trend**: entities merged/split, review-queue inflow/outflow, and duplicate
  density over time, charted from `run_stages` promoted counters (candidate pairs, pairs
  above auto-merge, entities created/merged/split/retired, edges cut, review additions,
  durations) across recent runs.
- Last-run strip: mode, status, duration, what changed — one click into Runs.
- Attention nudges: "14 reviews waiting", "last night's run retried twice on transient IO",
  "your config draft v7 is unpublished".

**Backed by:** `/metrics`, `/runs`, `/jobs`, `/reviews` (count). **Needs:** nothing hard —
a small aggregated-counters read (per-run counter series) would avoid N calls (§7.13).

### 5.2 Golden records browser + entity detail

- **Browser**: virtualized, cursor-paged grid over golden records with search (name/email
  today), snapshot indicator, and column set matching the nine canonical attributes.
- **Entity detail** — the page that sells the engine's transparency:
  - The golden record up top; below it, **members side-by-side** (every source record in the
    entity, per source system).
  - **Per-field provenance** from `golden_lineage`: for each attribute, which member record
    won and by which survivorship rule ("email came from crm:0091 via `source_priority`").
    Cloudingo has nothing like this post-merge; it is our explainability story made visible.
  - **History timeline** from `entity_events`: created, members added/removed, merged, split,
    edges cut — each event expandable to its details.
  - **Actions**: unmerge (pick members to split out → becomes `never` assertions, §5.3),
    "find similar", jump to the runs that touched this entity.

**Backed by:** `/golden-records`, `/golden-records/{entity_id}` (`entity_detail` returns
golden + members + lineage + events). **Needs:** the unmerge helper that resolves member
pairs from `entity_events` into `never` assertions (§7.5); richer search/sort/filter later
(§7.14).

### 5.3 Duplicates & merge review — the killer screen

This is where Cloudingo customers live all day, and where we win or lose. Two tabs, one
mental model.

**Reviews (the steward inbox).** The engine already produces a real clerical-review queue:
pairs whose match probability lands in the gray band (`review_low ≤ p < auto_merge`), plus
`never_unsatisfiable` escalations and coherence findings. The screen:

- Queue list with score, reason chip, sources involved, first/last seen run; filterable by
  reason/status/score band and paginated (both are backend gaps today — the route returns up
  to 500 open rows only, §7.4).
- **Decision panel**: the two records side-by-side with differing fields highlighted, and the
  **evidence waterfall rendered visually** — the stored `waterfall` blob (gamma levels and
  match weights per comparison) drawn as a tornado/waterfall chart with plain-language
  labels: "emails match exactly (+4.1), birth dates conflict (−2.3)". No competitor in this
  category shows *why*. This is the demo moment.
- Actions: **Match** (writes an `always` assertion), **Not a match** (`never`), **Dismiss** —
  the three existing resolutions, keyboard-driven (j/k to move, m/n/x to act) so working a
  100-item queue feels like triage in a mail client, not form-filling.
- **Bulk resolve**: select-all-matching-filter → one action. Backend gap: today this is N
  sequential calls each taking the tenant writer lock; the design doc's mass path (bulk
  assertions + one reconcile job) is §7.6.
- **Honest state chips** per decision (staged / applied / reconciled, §4.2), including the
  org-level banner "3 decisions queued — they apply when the current run finishes" (the
  staged-steward queue exists in the backend; its visibility route is §7.7).

**Duplicate groups.** Entities with ≥2 members — what the engine merged on its own:

- Group cards with member counts, sources, and (gap) the scores that drove the merge; drill
  into entity detail; **Undo this merge** — the same unmerge flow as §5.2.
- Browse of near-threshold auto-merges ("show me everything merged between 0.95 and 0.97")
  needs the `match_scores` read model (§7.8) — the table exists with full evidence and is
  currently read by nothing.

**Assertion library.** A third, quieter tab: every `always`/`never` the tenant has asserted
(who, when, note, active/retracted), with retraction, CSV bulk upload (engine already
supports it), and a **contradiction inspector** — the engine has a pure function that finds
unsatisfiable rule sets (a `never` inside an `always`-connected component); surfacing it
("these 3 rules can't all hold — here's the cycle") turns a silent frustration into a
feature. Listing and contradiction routes are gaps (§7.9).

### 5.4 Runs & jobs monitor

- **Active run view**: live stage checklist (init → ingest → standardize → match → reconcile
  → assemble) from `jobs.progress`, per-stage durations, live counters; cancel (honest
  kill-and-resume semantics) and resume for failed/canceled jobs.
- **History**: runs table with mode, status, duration, config hash, model version, rebuild
  reason; per-run counter detail from `run_stages`; failed runs show `error_class` +
  `error_detail` with retry/disposition explained in words ("transient IO — retried
  automatically in 30s, attempt 2 of 3").
- **Schedules**: list/create/delete against existing routes; cron entry with a humane
  builder + next-fire preview; the system-owned correction-pass schedule shown read-only
  with its config origin. Enable/disable toggle is a small gap (column exists, route
  doesn't, §7.10).

**Backed by:** `/jobs*`, `/runs`, `/schedules*`. **Needs:** job logs route for raw stage
stderr (§7.11); "triggered by" attribution (schedule vs user) (§7.12).

### 5.5 Sources & the import experience

Two distinct flows, deliberately separated:

**Import to an existing source** (daily-driver, drag-and-drop):

- Drop a CSV/Parquet onto the source card → upload via the existing multipart import route
  (256 MiB cap, far beyond Cloudingo's 20 MB) → the enqueued incremental run appears inline
  with live progress.
- **Receipts**: per-delivery outcome from `ingest_batches` — new / changed / unchanged /
  tombstoned / resurrected counts, so "did my file do anything?" has an answer (an exit-10
  no-op is shown as "0 new rows — identical delivery", not as a failure). Receipt route is a
  gap (§7.15).

**New-source wizard** (the guided "workthrough" the user asked for):

1. **Upload a sample** file (or point at one already delivered).
2. **Profile**: column names, types, fill rates, sample values.
3. **Map** columns to the nine canonical attributes (given/family name, email, phone,
   address line, city, region, postal, birth date) with suggested mappings; unmapped columns
   are kept as metadata — say so, it's a selling point (nothing is dropped).
4. **Identity & ordering**: record-id column, updated-at column, and the source's
   survivorship `priority_rank` relative to existing sources.
5. **Preview matches before commit**: run the sample against the existing corpus in a
   score-only mode and show "would auto-merge: 812, would need review: 143" *before*
   anything is written. This mirrors Cloudingo's import-scan (their import is their
   strongest feature) — and it requires the engine's score-only match mode, which does not
   exist yet (§7.16). Phase-able: ship the wizard without step 5 first, add preview when the
   engine grows the mode.
6. **Commit**: publishes the config change (a new `sources.<name>` block — tier C, so the UI
   states plainly "this triggers a retrain and full rebuild, ~⟨estimate from run history⟩")
   and runs the first import.

**Resolved (was a hard blocker):** the dbt staging layer used to hardcode three sources
(`crm`, `billing`, `webforms`), so a genuinely new source name needed a generated staging
model, not just config. §7.17 shipped the config-driven `stg_records` model — one union arm
per configured source — so the wizard now commits a new source and runs the import without
an operator step.

### 5.6 Config studio — no raw YAML, ever

The API takes raw YAML; the backend design itself says user editing should be "via
templates, never raw YAML". The studio is that promise:

- **Thresholds**: two sliders (auto-merge, review-low) over a live histogram of recent match
  scores, with the gray band shaded — moving a slider shows "≈340 more pairs would enter
  review". Tier A change; publish label says "re-band + re-assemble".
- **Survivorship**: per-attribute rule-chain builder (validated → source priority → recency →
  frequency → completeness) as draggable pills; tier A.
- **Blocking & comparisons**: structured editors for blocking keys and comparison levels
  (exact / jaro-winkler with threshold / variant match / etc.), clearly marked tier B / C
  with their cost ("changes matching — retrain + full rebuild").
- **Version history**: every draft/published version with author, time, tier,
  changed-blocks; visual **diff between versions** (gap: no diff endpoint, §7.18 — v1 can
  diff client-side from two version bodies).
- **Publish flow**: validation errors surfaced at the exact field (the API already returns
  JSON-pointer paths); tier + estimated runtime (from run history) on the confirm; the
  enqueued jobs appear immediately in Runs.
- Operator-only blocks (tenant, storage, training, clustering…) are visible but locked for
  tenant admins, exactly matching the server's 403 behavior.

**Backed by:** `/config`, `/config/versions`, `:publish`, tier classification already
implemented server-side.

### 5.7 Campaign builder — "chat with your data" for segments

A campaign = a **saved segment** over golden records + an **action** + an optional
**schedule**. Everything compiles to primitives that already exist (a stored query, the
schedules table, jobs, webhooks) — no new engine machinery.

- **Build the segment** two interchangeable ways, always kept in sync:
  - **Visual filters**: attribute conditions, source membership, dedupe state ("was merged
    in the last 30 days", "entity has ≥3 members"), completeness/quality conditions.
  - **Conversation**: describe it in words — "everyone whose golden email came from webforms
    but who also exists in crm" — and the assistant (same tool loop as §5.8) drafts the
    filter set, shown visually for confirmation. The chat drafts; the user approves;
    the saved artifact is always the inspectable structured filter, never a prompt.
- **Preview** instantly against the snapshot-pinned read API with count + sample rows.
- **Actions**: export (CSV now; destinations later), deliver to a webhook, or feed a
  maintenance job. **Schedule** it with the existing cron machinery ("every Monday 8am,
  export new members of this segment").
- Campaign runs land in Runs like everything else; each has a delivery history.

**Needs:** a saved-segments store (control-plane table) and a parameterized export job
(§7.19). Both small; the segment language deliberately starts as "filters the read API can
already evaluate."

### 5.8 AI assistant — "talk with your data"

Scope per the user's framing: the assistant understands **the metadata around what has run**
and **the actual golden records** — and nothing else in v1.

- **Grounding, exactly two corpora:**
  1. **Run/config/review metadata**: `runs`, `run_stages` counters, job history and
     dispositions, config versions with tiers and changed blocks, review-queue statistics,
     audit entries. This answers "what happened / what changed / why did it fail":
     "last night's run merged 214 entities and sent 37 pairs to review; two more than usual
     because you lowered review-low on Tuesday (config v9)."
  2. **Golden records** via the snapshot-pinned read API: search, entity detail, lineage,
     duplicate groups. This answers "who/what is in my data": "show me entities merged this
     week that came from the webforms source."
- **Mechanics**: Anthropic API from the BFF (never the browser); the model gets a **fixed
  toolbox of read-only, tenant-scoped endpoint wrappers** — the same viewer-role surface a
  human viewer has, enforced by the same credential, so the assistant is *provably* unable
  to see another tenant or mutate anything. Streaming responses; every answer cites which
  tool calls produced it (expandable), so trust is inspectable.
- **Product placement**: a full Assistant page for open-ended exploration, plus contextual
  entry points — "explain this run" on a run page, "explain this score" on a review pair
  (it has the waterfall), "explain this merge" on an entity timeline.
- **v2 (explicitly not now)**: proposing actions — drafting a merge decision, a threshold
  change, a campaign — always as a staged proposal a human approves, never direct execution.

This is a category first: Cloudingo and DemandTools have nothing conversational; reviews of
the whole category ask for AI assistance with rule building and match explanation. We have
the two ingredients competitors lack: real probabilistic evidence per pair, and a clean
metadata ledger of every run.

### 5.9 Super-admin console

The platform-operator cockpit, in the same app behind the `is_super_admin` flag:

- **Tenant directory**: every org with state (provisioning / active / suspended / purging),
  record/entity counts, last run, open reviews, config version. Needs the org-list route —
  today the API can address one org but cannot enumerate them (§7.1).
- **Tenant detail & lifecycle**: provision (exists end-to-end: dedicated Postgres database +
  lake namespace + seeded config v1 + one-time admin key); **suspend / resume / purge** —
  the states exist in the schema and the guards already refuse work for non-active orgs,
  but no routes flip them; purge (drop database + delete S3 prefix + 30-day grace, per
  backend-design §7) is entirely unimplemented (§7.2). The console designs for the full
  lifecycle; buttons light up as routes land.
- **Onboarding flow**: create tenant → watch the provision job's stages live → hand off the
  one-time admin key (shown once, exactly as the API behaves) → "invite first member".
- **Impersonation** entry (§2.3) from every tenant row.
- **Global job queue**: all orgs' active/queued jobs, dispatcher health, retry storms —
  needs a cross-org jobs view (§7.3).
- **Cross-tenant audit feed**: filterable by actor/org/action — needs the audit read route
  (§7.20).
- **Plan/billing column**: placeholder only ("—"), reserved for the Stripe phase; the org
  `resource_class` (S/M/L) named in backend-design §7 is the natural hook when it arrives.

---

## 6. Cloudingo parity & differentiation matrix

*Competitor feature/pricing detail lives in research-cloudingo.md; this matrix is our product's parity and differentiation stance, not a restatement of their product.*

Legend: **Have** = engine/API supports it today, UI just renders it · **Partial** = core
exists, missing a listed gap · **Gap** = needs backend work (§7) · **Roadmap** = consciously
later phase.

> **This matrix was audited against the code and corrected. It had drifted in one
> direction only: every wrong row understated what was built.** Eight rows moved up —
> mass merge from **Gap**, protected records and synonym lexicons from **Roadmap**,
> and pre-merge preview, post-merge audit, undo/unmerge and exportable reports from
> **Partial** — because each names a gap that a shipped route already closes. One row
> moved the other way for honesty: mass update/delete is **Partial**, not **Roadmap**,
> since mass update ships and mass delete does not exist at all.
>
> Two consequences. **No `Gap` row remains**, which satisfies that line of the §9
> go-to-market checklist. And a status column is only worth its ink if it is checked
> against `.route(` in `er-server/src/lib.rs` — a claim here is a hypothesis, and the
> drift above was costly enough to reach a tracking ticket that repeated it.

### 6.1 Table stakes (must have to be in the conversation)

| Cloudingo capability | Ours | Notes |
|---|---|---|
| Saved reusable match-rule sets | **Have** | Config-versioned blocking + comparisons; stronger: versioned, diffable, tiered |
| Spread of match styles, per-field control | **Have** | Probabilistic comparison levels (exact, jaro-winkler, variants…) supersede their 13 string styles |
| Fuzzy matching with thresholds | **Have** | Full probabilistic scoring — with confidence, which they lack |
| Scoped/conditional matching, group-size rules | **Partial** | Blocking + thresholds cover most; per-filter scope conditions are a config-studio roadmap item |
| Cross-source matching | **Have** | Native — the engine's entire premise |
| Side-by-side manual merge with field picker | **Partial** | Side-by-side + lineage exist, and per-field override now ships as `POST .../mass-update` — 11 overridable golden columns (er-golden SCALAR + ADDRESS), set or clear, staged and drained by `apply_corrections`. The remaining gap is narrower than it was: the override is a bulk post-assembly action, not a field picker inside a merge dialog |
| Mass merge | **Have** | `POST .../reviews/bulk-resolve` — bulk assertions and one reconcile job, exactly as §7.6 specified. Theirs is capped at one page at a time |
| Scheduled automated merge | **Have** | Auto-merge above threshold + cron schedules |
| Master-record selection rules | **Have** | Survivorship chains (priority, recency, frequency, completeness, validated) |
| Field-level survivorship incl. override-when-blank | **Have** | Per-attribute rule chains |
| Exception routing to human review | **Have** | The gray band **is** this, principled instead of ad-hoc |
| Protected / excluded records | **Have** | `never` assertions cover pair-level, and record-level flags ship as `.../records/protect`, `/unprotect`, `/suppress`, `/unsuppress` |
| Import with dedupe, field mapping, insert-vs-update | **Partial** | Import, content-hash change detection and match-before-insert preview all ship (`.../match-preview`, score-only mode). Remaining gap is insert-vs-update policy on the import itself, not the preview |
| Mass update / mass delete | **Partial** | Mass update ships as `POST .../mass-update` over the 11 overridable golden columns. **Mass delete does not exist** — no route, no job |
| Pre-merge preview | **Have** | `.../merge-plans` plus the `.../match-scores` read model §7.8 asked for, and `.../match-preview` |
| Post-merge audit with per-record IDs and user | **Have** | `entity_events` + lineage + `audit_log`, whose `actor` column carries person-level attribution; the BFF writes it on every mutation |
| Undo / unmerge | **Have** | Event-sourced history, never-assertions, correction pass, and the unmerge helper §7.5 asked for: `POST .../golden-records/{entity_id}/unmerge`. Structurally better than their 30-day backup copy |
| Exportable logs/reports | **Have** | Merge-plans exports CSV and saved segments ship as `.../segments`, which is the §5.7 generalization |
| Role-based permissions | **Have** | Four roles enforced server-side |
| Shared rule libraries | **Have** | Config is org-shared and versioned by nature |
| Synonym/nickname handling | **Have** | Variant matching in comparisons, plus user-editable lexicons at `.../lexicon` |
| SOC 2 / encryption posture | **Roadmap** | Phase 4 per backend-design §15; required before enterprise deals, not before first design partners |

### 6.2 Differentiators to lead with

1. **Explainable ML matching** — per-pair probability + evidence waterfall, rendered (§5.3).
   Their 13 string styles have no confidence and no why.
2. **Provenance you can see** — per-field lineage on every golden record (§5.2). Post-merge,
   Cloudingo shows you a record; we show you *why every field is what it is*.
3. **Event-sourced undo** — full entity history, principled unmerge via assertions +
   correction pass; no 30-day backup window, conversions-not-undoable caveats, or per-merge
   backup slowdowns.
4. **Multi-source by design** — CRM + billing + webforms + any tabular source in one entity
   graph. The single most-requested thing Cloudingo can't do.
5. **Live data quality** — dashboard computed from real run counters on demand, vs their
   weekly-refresh-only score.
6. **AI-native** — the assistant (§5.8) and conversational campaign builder (§5.7). Nothing
   in the category has this.
7. **Speed + volume honesty** — snapshot-pinned virtualized browsing, no per-page mass-merge
   cap, no record-count tax, no import 20 MB limit (ours is 256 MiB).
8. **No email-your-rep** — every capability self-serve, including new sources (once §7.17
   lands) and tenant onboarding (fully automated provisioning already works).
9. **Prevention-ready architecture** — a real-time score/decide API is a natural engine
   extension (score-only mode §7.16 is its seed); their prevention story is a $10k tier with
   1,000 calls/day. (Roadmap, but the architecture makes it credible.)

### 6.3 Their strengths we must respect (not dismiss)

- Their **import wizard** is genuinely good (rescan-with-looser-filters, import rules,
  templates); §5.5 is designed to meet it, not just match checkboxes.
- Their **reporting depth** (18 reports, pre-merge sign-off exports, scheduled report
  delivery) — our §5.7 campaigns + run history must cover the top use cases (merge audit,
  pre-merge review export) by GTM.
- **Undo restoring Salesforce relationships/lookups** is deep domain work; our equivalent
  claim must stay scoped to what the event log actually restores until the Salesforce phase.

---

## 7. Backend gaps the UI requires (the next backend milestone, prioritized)

Phase letters refer to §9. Each item is small-to-medium API work unless marked **engine**.

> **This list is nineteen-twentieths done, and said otherwise until it was audited
> against `.route(` in `er-server/src/lib.rs`.** Only **7.2's purge half** and **7.11**
> are outstanding; everything else ships. The `Status` column below is what changed —
> the `Gap` text is left as written so the original ask stays legible.
>
> For the record of what the control plane actually serves: **88 distinct `/v1`
> routes**. Count it with
> `grep -oE '\.route\(\s*"[^"]+"' rust/crates/er-server/src/lib.rs` — and note that
> `.route(` is frequently split across two lines, so a regex anchored to one line
> undercounts badly (25 instead of 90). Count the `.route(` occurrences and the
> captured paths and require them equal before trusting either number.

| # | Gap | Needed by | Status |
|---|---|---|---|
| 7.0 | **CORS or same-origin BFF** (chosen: BFF, §4.3) + **users / org_members / sessions** + per-user actor attribution into `audit_log` and `created_by` fields | A | **done** — BFF ships; identity lives in the BFF's own store (`lib/bff/members`, `/settings/members`); `audit_log.actor` and `created_by` are populated |
| 7.1 | `GET /v1/orgs` — list/enumerate tenants (with state, counts) | A | **done** |
| 7.2 | Org lifecycle routes: suspend / resume / purge (purge = drop tenant database + delete S3 prefix + key revocation, with grace period; guards for non-active orgs already exist) | D | **partial — the one real gap.** `suspend` and `resume` ship; **`purge` does not exist** |
| 7.3 | Cross-org jobs view for the global queue | A (read-only) | **done** — `GET /v1/jobs` |
| 7.4 | Review queue: pagination, filters (status / reason / score band), single-review GET | B | **done** — `reviews_list` is keyset-paginated (`{items, next_cursor}`) with passthrough filters; `review_detail` serves the single GET |
| 7.5 | **Unmerge helper**: resolve an entity's member pairs from `entity_events` and post the `never` assertions in one call (named in backend-design §6) | B | **done** — `POST .../golden-records/{entity_id}/unmerge` |
| 7.6 | **Mass merge / bulk resolve**: accept a batch of assertions + enqueue one reconcile job (vs N writer-lock round-trips) | B | **done** — `POST .../reviews/bulk-resolve` |
| 7.7 | Staged-steward-queue visibility (`pending_count` exists unrouted) — powers "3 decisions queued" | B | **done** — `.../staged`, over the `staged_steward_action` entity |
| 7.8 | `match_scores` read model: browse pairs by score band with evidence (auto-merged browse, richer previews) | B | **done** — `.../match-scores` and `.../duplicates` |
| 7.9 | Assertions: list route + contradiction-check route (engine functions exist: `active_assertions`, `check_contradiction_1`) | B | **done** — `.../assertions` and `.../assertions/contradictions` |
| 7.10 | Schedule enable/disable + update (column exists) | B | **done** — `.../schedules/{schedule_id}` |
| 7.11 | `GET /jobs/{id}/logs` — persist + serve per-stage stderr (design §14 names it) | B | **outstanding.** `/cancel`, `/resume`, `/tasks` and `/tasks/{task_id}/clear` all ship; no `/logs` route exists |
| 7.12 | Job attribution columns (`created_by`, `schedule_id`) so Runs can say "by Jane" / "by nightly schedule" | B | **done** — both columns exist on the `job` entity |
| 7.13 | Small aggregated metrics read (counter series across runs) for dashboard charts | A (nice-to-have; N calls works) | **done** — `.../metrics`, over `metric_snapshot` |
| 7.14 | Golden-records search/sort/filter beyond 3-column ILIKE (FTS later) | C | **done** — search, sort and filter ship on `.../golden-records`; FTS remains the deliberate later step |
| 7.15 | Import receipts route over `ingest_batches` | B | **done** — `.../imports/recent` |
| 7.16 | **Engine: score-only match mode** (no writes) — import preview (§5.5), future prevention API (design §11/§12 name it) | C | **done** — score-only mode plus `.../match-preview`. The prevention API it unblocks is still unbuilt, and is tracked as an epic rather than here |
| 7.17 | **Engine: config-driven dbt staging** — ~~remove the crm/billing/webforms hardcoding so sources are self-serve~~ shipped: the unified `stg_records` model renders one union arm per configured source | done | **done** |
| 7.18 | Config diff endpoint (client-side diff acceptable for v1) | C | **satisfied client-side** — `.../config/versions` and `.../config/versions/{version}` make both sides fetchable, which the item explicitly allows for v1. No server-side diff route exists |
| 7.19 | Saved segments table + parameterized export job (campaigns) | C | **done** — `.../segments` |
| 7.20 | Audit read route (org-scoped for tenants, global for super admins); add the missing `webhook.delete` audit write | A (super-admin), D (tenant-facing) | **done** — `GET /v1/audit` and `GET /v1/orgs/{org}/audit`; the `webhook.delete` write exists |

Deliberately **not** on the list: SSE/websockets (polling is fine through GTM),
billing/metering, rate limiting (WAF handles prod — infrastructure §4.1), Salesforce
connector. OIDC/SSO left this list: §2.4 specifies it, and it is BFF-only work — the one
item that needed zero rows in this table.

---

## 8. Stack recommendation

Chosen for the two locked requirements — **very performant** and **beautiful, with modern
charting and animation** — plus the practical one: the largest component and talent pool for
the data-dense screens we need (grids, diffs, waterfalls, chat).

- **React + TypeScript on Next.js** — the app shell, routing, and server-side data access
  (the BFF from §4.3 lives here, so one deployable serves UI + session layer). Server
  components keep first paint fast; client components take over for the interactive grids.
- **Tailwind CSS + shadcn/ui (Radix primitives)** — an ownable design system rather than a
  themed component framework: we control the look completely (the "beautiful, not a CRM"
  requirement), with accessibility solved at the primitive layer.
- **TanStack Query / Table / Virtual** — server-state caching with polling built in
  (job progress), and virtualized tables that stay at 60fps over 100k-row golden-record
  sets — the direct answer to "Cloudingo is slow at volume".
- **cmdk** for the ⌘K palette — the de-facto standard behind the best-in-class palettes.
- **Framer Motion** for animation — state-explaining motion (merge collapse, queue triage
  transitions) with spring physics, cheap to keep tasteful.
- **ECharts** for charts (score histograms, waterfall/tornado evidence, counter trends) —
  canvas-rendered, handles large series without jank; **visx** as the escape hatch if a
  bespoke visualization (the evidence waterfall) outgrows it.
- **Vercel AI SDK pattern** (streaming UI over the Anthropic API from the BFF) for the
  assistant and the conversational campaign builder.

One repo directory (`frontend/`), its own lockfile and CI job, mirroring how `server/` is a
standalone uv project today.

---

## 9. Phased build plan & go-to-market readiness

Each phase is shippable to design partners on its own; order maximizes learning per unit of
build.

**Phase A — "See your data."** Identity layer + BFF (§7.0), app shell + ⌘K palette,
dashboard, golden-records browser + entity detail (read-only), runs monitor (read-only),
super-admin tenant directory (§7.1, §7.3) + impersonation. *Outcome: a demoable product a
design partner can log into and be impressed by; validates the read paths and the design
language.*

**Phase B — "Fix your data."** The review inbox with evidence waterfalls, merge/unmerge and
the assertion library (§7.4–§7.9), bulk resolve, staged-state honesty, imports to existing
sources with receipts (§7.15), schedules management, job cancel/resume + logs (§7.10–§7.12).
*Outcome: a steward can do their entire job in our app — this is the Cloudingo-replacement
threshold for existing-data cleanup.*

**Phase C — "Grow your data."** New-source wizard (with §7.16/§7.17 landing the preview and
self-serve activation), config studio, campaign builder (§7.19), AI assistant. *Outcome: the
differentiation story is real, not slideware; tenants expand usage without operator help.*

**Phase D — "Run the business."** Tenant lifecycle routes wired to the console (suspend /
resume / purge, §7.2), tenant-facing audit feed (§7.20), hardening + performance pass,
empty-state/onboarding polish. *(Billing/Stripe: the phase after this, out of scope now.)*

### Go-to-market readiness checklist

We are ready to sell against Cloudingo when all of the following are true:

- [ ] Phases A–C complete (D can trail with design partners on manual lifecycle ops).
- [x] Every **Table stakes** row in §6.1 reads **Have** or **Partial-with-workaround** — no
      raw **Gap** rows remain. **Met.** Of the three rows this line called genuinely
      roadmap, two now ship outright (record-level protection via
      `.../records/protect`, synonym lexicons via `.../lexicon`) and the third is
      half-shipped (mass update ships; mass delete does not exist). The single
      remaining **Roadmap** row is SOC 2 posture, which is a programme rather than a
      feature and is tracked separately.
- [ ] A steward can run the full loop unassisted: onboard → add a source → import → review
      queue to zero → verify golden records with lineage → undo one merge → schedule the
      nightly run → build one campaign — with no operator intervention and no YAML.
- [ ] The demo script beats Cloudingo's on their own turf: import a messy file, watch the
      review queue explain itself, ask the assistant "what did that import change?"
- [ ] Provisioning a new tenant end-to-end (dedicated database, seeded config, admin key,
      first login) takes under five minutes, self-serve from the super-admin console.
- [ ] p95 interactions: grids and palette under 100ms perceived, golden-record pages under
      1s on a 1M-record tenant; a run's progress visibly ticks within 2s of a stage change.
- [ ] Pricing page can honestly say: multi-source, no record tax, no per-object rep emails,
      monthly billing available — the four packaging wedges §6.2 identifies.

---

*Sources: backend surface inventory of `server/src/erserver/` and `src/er/` (September 2026,
this repo); Cloudingo product research from cloudingo.com (features, pricing, security, FAQ),
help.cloudingo.com documentation, and G2/Capterra/TechRepublic reviews.*
