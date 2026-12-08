# Where AI runs: the control plane owns unattended AI

The decision record for #1611 (epic #1603, "AI makes the call within the
dataset's policy"). Reached from [`../SKILL.md`](../SKILL.md).

## Contents

- The question
- What exists
- The decision
- Why not the web app
- The data boundary, per use
- Settings, keys and cost
- The provider: Claude on Amazon Bedrock (#1812)
- Phases
- What #1613 built
- What #1614 built
- What #1617 built
- What #1618 built
- What the prototype proves

## The question

Every AI call in the product runs inside the Next.js app on a person's
request. Epic #1603 adds two kinds of AI work that no browser is watching:

- **A decision after a scheduled run** (#1613). A dataset whose policy says
  `review.ai.mode: decide` must have its grey-zone pairs judged when the run
  that produced them finishes, at 03:00, with nobody signed in.
- **An API caller with a tenant key** (#1618). Recommendations, source
  analysis and survivorship suggestions must be operations in the public
  contract, callable with `$ER_API_KEY` like everything else.

Where does that code run?

## What exists

- **The model calls** are in `frontend/src/lib/` — `adjudicate/` (review
  recommendations), `assistant/`, `config-ai/`, `enrich/` — all on
  `@anthropic-ai/sdk`, server-only, behind BFF routes.
- **Org settings** (on/off, model, a bring-your-own key) are the web app's
  `erweb.org_ai_settings`; the key is sealed under `ERWEB_CREDENTIAL_KEY`
  (`frontend/src/lib/ai/config.ts`, `resolve.ts`). er-server has no secret
  sealing of its own today.
- **Metering** is `erweb`'s usage table (`frontend/src/lib/usage/record.ts`).
- **Recommendations** are stored in `erweb.review_recommendations`, never in
  `pair_label`, and `propose.ts` states the reason: it "keeps the arrow to
  er-server pointing one way" — the web app depends on er-server, never the
  reverse.
- **No channel runs from er-server to the web app.** The dispatcher, task
  pods and er-server call AWS and the lake; nothing calls the BFF.
- **The public contract** is derived from er-server's handler source
  (`er-api-spec`), and the public `api.dupezero.com/v1/*` proxy forwards only
  operations in `openapi.public.json` to er-server.
- **Bedrock**: when this was decided, the pod-identity permission existed
  (`infra/terraform/envs/dev/bedrock.tf`) and model access waited on an
  account-owner agreement. Since 2026-12-06 Bedrock is the deployment's
  provider — see "The provider" below.

## The decision

**er-server owns AI work that runs without a person present, and every AI
operation that belongs in the public contract.** A new crate, `er-ai`, holds
the provider seam and the prompts; er-server handlers and dispatcher jobs call
it. The web app keeps the interactive assistant (streaming chat, E32's
generated UI) and, until each is moved, its existing interactive routes.

## Why not the web app

The alternative was a dispatcher job that calls an internal Next.js route,
reusing the TypeScript prompts. It loses on four counts:

1. **It reverses the dependency arrow** `propose.ts` names. A run's last step
   would depend on the web tier being up, reachable from the task pods, and
   holding a new service credential — a second auth model for one feature.
2. **The public contract cannot describe it.** Operations are derived from
   er-server handlers; a BFF-served operation needs a second contract source
   and a second proxy path, against the "one upstream path" gate.
3. **The decision lands in er-server anyway.** An AI verdict resolves through
   `resolve_review`, writes always/never assertions and the audit log — all
   er-server state. Routing it through the web app is two hops and two failure
   modes for one write.
4. **Policy belongs with the data it governs.** `review.ai` is dataset config,
   versioned and published by er-server; the job that enforces it should read
   it where it lives.

The cost of the decision is real and is why it is phased: the prompts are
ported to Rust (one implementation per use, the TypeScript copy retired when
its route forwards), and er-server gains secret sealing for bring-your-own
keys.

## The data boundary, per use

| Use | What reaches the model | Never |
|---|---|---|
| Review decision / recommendation (#1613) | the two records' mapped attribute values and the matcher's probability, as today | any other record, raw source rows, tenant ids |
| Source analysis (#1614) | column names, fill rates, type-cast rates, value *shapes* | values |
| Survivorship suggestion (#1617) | per-source, per-attribute statistics (fill, recency, validity, agreement) | values |
| Config assistants (#1717) | one rule's text (explain); the published config and the request (draft); the mapped attribute names (starter) | record values, profiles, any other dataset's config |
| Profile narrative (#1718) | the stored profile's statistics, read with values redacted and reduced to an allowlist: rates, lengths, the top value's share, findings, candidate-key costs | `top_values`' values, `lex_*`, `num_*`, a finding's `detail` |
| Enrichment (#1718) | one golden record's enrichable fields (names, email, phone, birth date, address parts) | any other field or record |

Record values are untrusted data in every prompt: the adjudication system
prompt already says so, and the port keeps it verbatim.

## Settings, keys and cost

- **The org's AI switch beats everything.** `enabled: false` stops every AI
  path, interactive or unattended, including a dataset whose policy says
  `decide`.
- **Settings move to er-server's catalog** (an `org_ai_settings` entity, the
  web settings page forwarding to it), so the job and the handler read the
  same row. Until a bring-your-own key can be sealed in er-server, unattended
  work runs on the deployment's provider — Bedrock, or the first-party API on
  `ER_ANTHROPIC_API_KEY` — and an org that brought its own key is not run
  unattended: it is told so, rather than silently billed to the deployment.
- **Cost guard.** `review.ai.max_decisions_per_run` (default 200) caps one
  run; at the cap the rest stay in the queue and the run says how many were
  left. Every call is metered by org, dataset, use and tokens.
- **Model.** On the first-party API, the org's chosen model, else
  `claude-opus-5-5`; on Bedrock, the deployment's inference profile (below).
  Adjudication runs at `output_config.effort: low` — a one-pair judgement, not
  a long task — with structured output (`output_config.format`) and, on the
  first-party API, the server-side refusal fallback; a refusal is recorded as
  `skip`, never as a verdict.

## The provider: Claude on Amazon Bedrock (#1812)

The owner decided on 2026-12-06 that the AI features run on **Claude on
Amazon Bedrock**, authenticated by the pods' own AWS identity (EKS Pod
Identity), rather than an `ANTHROPIC_API_KEY` deployment secret. Both sides
switch by environment, and with nothing set behave exactly as before:

| Process | Variable | Meaning |
|---|---|---|
| er-server (er-api, er-dispatcher) | `ER_AI_PROVIDER` | `anthropic` (default when unset) or `bedrock` |
| er-server | `ER_AI_BEDROCK_MODEL` | the inference profile, default `us.anthropic.claude-opus-5-5` |
| er-server | `AWS_REGION` | the region Bedrock is called in |
| web | `ERWEB_AI_PROVIDER` | `anthropic` (default) or `bedrock` |
| web | `ERWEB_ASSISTANT_MODEL`, `ERWEB_ENRICH_MODEL` | inference-profile ids on Bedrock; unset, `us.anthropic.claude-opus-5-5` |

**The seam.** `er_ai::anthropic` keeps the request and the reply shared — the
body, the retry loop, the classification into Answered / Refused / Truncated —
and a `Transport` sends one attempt. The first-party transport is in `er-ai`;
the Bedrock one is `er_server::bedrock`, because `aws-sdk-*` may only be an
er-server dependency. It is `aws-sdk-bedrockruntime` `InvokeModel` with the
JSON body passed through as a blob, built like every other AWS client there
(ring-backed HTTPS, the default credential chain, which in a pod is Pod
Identity's container provider; no SSO profile locally). The SDK's own retries
are off: er-ai's loop retries, so both providers back off by one set of rules.

**What changes on the wire.** The body names no `model` (it is in the path,
`/model/<profile>/invoke`), carries `anthropic_version: "bedrock-2023-05-31"`,
and carries any beta in an `anthropic_beta` array. Structured output and effort
are unchanged.

**What Bedrock does not support, and what replaces it:**

- **Server-side `fallbacks`** — not sent, and neither is its beta. A refusal
  is recorded as the abstention it always was; there is no in-call retry on a
  fallback model.
- **Web search and web fetch** — no er-server prompt uses them. Nothing to
  replace.
- **An org's model choice on the deployment's provider** — an org's choice is
  a first-party model id, which Bedrock does not know by that name, so a call
  on the deployment's provider invokes the deployment's profile. The choice
  still applies to an org that brought its own key.

**Errors keep the retry semantics** (`er_ai::bedrock`):
`ThrottlingException`, `ModelNotReadyException`, `ServiceUnavailableException`,
`InternalServerException` and `ModelTimeoutException` retry;
`ValidationException`, `ResourceNotFoundException`, `ServiceQuotaExceeded` and
`ModelErrorException` do not. **`AccessDeniedException`, or `Operation not
allowed` / missing use-case details / "not authorized to perform this action"
before the account has model access, is a refusal of access**
(`CallError::AccessRefused`): never retried, a 503 that says
an operator must grant it on an interactive operation, and a non-retried
precondition failure on the `ai_review` job. Bedrock's own message can name
the role and the account, so it goes to the log, never to a response.

**One meter.** Usage is read from the `InvokeModel` body, and the model
recorded is the profile invoked (`us.anthropic.claude-opus-5-5`), so a usage
row says the call went to Bedrock. The actor of an AI decision is
`ai:<profile>`.

**"Not configured" is provider-aware.** With `ER_AI_PROVIDER=bedrock` no key is
needed; without `AWS_REGION`, or with an unknown provider, the 503 (and the
`ai_review` job's failure) names that instead of a missing key. A source
analysis or survivorship suggestion still answers 200 with `ai_status: no_key`.

**Bring-your-own keys stay first-party.** An org's own key is an Anthropic
key: er-server sends it to the Anthropic API whatever the deployment runs on,
and the web app uses the first-party SDK for it. Unattended work still refuses
an own-key org (phase 1).

**The unattended job's pod signs as itself.** `ai_review`'s `adjudicate` task
runs in a task pod as `er-runner` (or the org's tenant runner), not as
`er-api`. On Bedrock its work order carries no secret — only the region and the
profile — and the pod signs with its own Pod Identity. That is why the runner
roles hold `bedrock:InvokeModel` beside `er-api` (#1814), and why dev `ci`
binds `er-runner`; a runner role without it fails the job with a refusal of
access while every interactive operation still works. The alternative that
would keep Bedrock off the runner identity — relaying the call through er-api's
attempt channel — is not built.

**The chart** sets the variables from one `ai` block in `values.yaml`
(`provider: bedrock`, `model: us.anthropic.claude-opus-5-5`) on er-api,
er-dispatcher and er-web; the kind profile sets none. `AWS_REGION` comes from
the Pod Identity webhook. The model must have an agreement in
`envs/core/bedrock.tf`.

**The web app** keeps the interactive assistant. With `ERWEB_AI_PROVIDER=bedrock`
its deployment path uses `@anthropic-ai/bedrock-sdk`'s `AnthropicBedrock`
(`frontend/src/lib/ai/client.ts`) on the pod's AWS credentials, which EKS Pod
Identity injects into every container of the merged web-api pod — `er-web`
included (`AWS_REGION`, `AWS_CONTAINER_CREDENTIALS_FULL_URI`, the token file;
read on er-dev `ci` on 2026-12-06). The TypeScript client sets the body's
`anthropic_version` from its own SDK release.

**Switching back** is unsetting `ER_AI_PROVIDER` / `ERWEB_AI_PROVIDER` (or
setting them to `anthropic`) with `ANTHROPIC_API_KEY` in the web app's secret.

## Phases

1. **This spike (#1611):** the decision, `er-ai` with the provider seam, the
   Anthropic Messages client and the adjudication prompt ported verbatim,
   tested against a local mock of the API.
2. **#1613:** `org_ai_settings` in the catalog, the `review.ai` config block,
   a dispatcher job that adjudicates a finished run's grey band through
   `er-ai` and resolves with actor `ai:<model>`, metering, and the review
   screen's "Decided by AI" with Undo.
3. **#1614, #1617:** source analysis and survivorship suggestions as
   er-server operations; the BFF routes become forwards.
4. **#1618:** the operations enter the public contract.
5. **Later:** bring-your-own keys sealed in er-server (AES-256-GCM under its
   own key), migrated from `erweb`; the Salesforce client secret, stored
   unencrypted today, moves under the same sealing.

## What #1613 built

The unattended half, as it stands (children #1653 and #1654):

- **The policy** is `review.ai { mode: off | recommend | decide,
  min_confidence (0.9), max_decisions_per_run (200) }` in `er-config`. It is
  versioned with the YAML but **kept out of `config_hash`**: the hash is the
  run fingerprint, and a policy toggle must not promote the next incremental
  run to a full rebuild that computes the same corpus.
- **The switch** is `public.org_ai_settings` behind `GET`/`PUT
  /v1/orgs/{org}/ai-settings`. The web app reads and writes it there and keeps
  only the sealed key; an org whose only row was the old `erweb` one is copied
  up the first time the web app reads it. `PUT` with `enabled: false` also
  cancels the org's queued or running `ai_review` jobs.
- **The job** is kind `ai_review`: control `prepare` → pod `adjudicate` →
  control `settle`. A succeeded `run_all_*` queues one (idempotency key
  `ai-review:<run id>`) when the org's switch is on, the org is not on its own
  key and the dataset's policy is not `off`; `POST
  /v1/orgs/{org}/datasets/{ds}/ai-review` queues one by hand.
- **The key** reaches only er-api and er-dispatcher (`er-platform.anthropicEnv`,
  from the web app's `ANTHROPIC_API_KEY` secret key, optional). er-api hands it
  to the `adjudicate` pod in that attempt's work order `connection`, the
  Salesforce-credential precedent; the task template still carries no secret.
  No key → `prepare` fails the job naming `ER_ANTHROPIC_API_KEY`. On Bedrock
  (#1812) there is no key: the `connection` carries the region and the
  profile, and the pod signs with its own identity.
- **Each pair is judged once.** The pod reads open grey-band pairs in queue
  order (`created_at`, then id) after a cursor — the newest row of
  `public.ai_adjudications` — so a pair the model left, or a decision a person
  undid, is never sent again, and the pairs a capped run did not reach are the
  next run's first.
- **A decision is a steward action.** `settle` re-reads the switch, stages
  `resolve_review` as `ai:<model>`, audits `ai.decide` with the model,
  confidence and reasoning, meters the job in `public.ai_usage_records`
  (abstentions included) and queues `apply_corrections`. The label the
  decision implies is recorded with origin `llm`, and only where the pair has
  no label — it never overwrites a person's.

## What #1614 built

Source analysis is the first **interactive** AI operation in er-server: a
person is waiting, so it runs inside the request on er-api, not as a job.

- **`POST /v1/orgs/{org}/datasets/{ds}/source-analysis`** (Steward+) takes
  `{source}` — a delivered source of any adapter, read from its latest raw
  tier-1 profile, which every delivery writes — or `{sample}`, statistics the
  caller measured (the CSV wizard's in-browser profile).
- **Only statistics and shapes cross.** `er_ai::source_analysis::SourceProfile`
  has no value field. er-server reduces a profile's `top_values` to shapes,
  letter case and a padded share, then drops them. A sample's shapes are
  re-shaped, so a value sent as a shape crosses as its shape.
- **The statistics' proposal always comes back.** That covers the record key
  (exactly unique, always present, and named or shaped like an identifier),
  the change time, name-hint mappings and the grain check. The model's reading
  is merged in only when the switch is on and a key reaches er-server, and
  every answer is re-checked against the profile. `ai_status` says which
  happened. An abstention is the statistics' proposal with the reason, never a
  guess.
- **An org that brings its own key** writes it through the web credential
  form. For interactive AI calls, er-server checks the org's authorization
  and AI settings, then opens its sealed row in `erweb.org_ai_settings` with
  `ERWEB_CREDENTIAL_KEY`. The envelope binds the org and the purpose `ai`.
  A missing or unreadable row suppresses the model call. During rollout, a
  private listener without the vault configured accepts the existing web
  app's per-request `x-er-ai-key` header.
- **Metered** in `ai_usage_records` with purpose `source_analysis` and
  `job_id = request:<v7>`, one row per request. Widening the purpose needed
  fixup `0008_ai_usage_purposes`, because the reconciler compares no CHECK
  constraints. `resync_accepted_values` is the reusable body for the next
  widening.
- **Grain fit is #1612's rules.** A delivered source's raw profile carries
  P015 when its latest delivery measured finer than the dataset's grain. That
  finding is the analysis' `finer_grain` warning, and the profile's findings
  travel in the response. Below P015's 20-row floor, or for a sample, the same
  rule's person-column evidence (`er_profile::finer_grain_columns`) warns on
  its own. The model can add a `grain_mismatch` with evidence, or confirm a
  warning, but cannot clear one.
- **Seam.** Cleanup proposals are `TransformRule`-shaped (`{"op": "trim"}`)
  for #1615's builder.

## What #1617 built

The second interactive AI operation, the same pattern as source analysis.

- **`POST /v1/orgs/{org}/datasets/{ds}/survivorship/suggest`** (Steward+)
  takes an optional draft `yaml`; without one it reads the active config. It
  returns per-attribute chains (`current` and `suggested`, without the terminal
  tiebreak) and a trust order (`rank` per source), each with a reason, plus
  the statistics it read. Apply what you accept to a draft and send it to
  `POST …/survivorship/preview` (#1616).
- **The statistics** (`er_cli::survivorship_stats`) come from scratch reads
  over snapshot-pinned temp views of the standardized records and
  `entity_membership`, for the attributes the golden stage elects (scalars and
  groups, as `er_golden::lineage` resolves them). Per source and attribute:
  fill, validity and agreement with another source on the same entity. Per
  attribute: contested entities, and how often the newest record carries the
  value most sources hold. A majority is counted in SOURCES, not records.
- **The baseline** puts `recency` first where the newest record usually
  carries the agreed value. It puts `source_priority` first where one
  source's agreement is clearly higher, and builds the trust order from those
  attributes. It puts `validated` first where validity separates sources. The
  model may fill gaps or confirm; the statistics' chains stand. Rules are
  limited to the election set (no `combined_list`, `sum` or `prioritized:`
  values).
- **Metered** as `survivorship_suggest` (fixup `0009`, the same
  `resync_accepted_values`). The AI switch and the own-key handling are
  `request_deployment`, shared with source analysis.

## What #1618 built

Every AI feature is now a public operation, through the same auth lattice:

| Operation | Role | AI off | No key |
|---|---|---|---|
| `POST …/reviews/{review_id}/recommend` | steward | 409 | 503 |
| `POST …/ai-review` | admin | 409 | 409 (own key) or a failed job |
| `GET …/ai-adjudications`, `POST …/reviews/{id}/undo-ai` | viewer, steward | — | — |
| `POST …/source-analysis` | steward | 200, `ai_status: off` | 200, `ai_status: no_key` |
| `POST …/survivorship/suggest` | steward | 200, `ai_status: off` | 200, `ai_status: no_key` |

- **The recommendation** is `er_ai::adjudicate` on one pair, inside the
  request. It is never applied or stored, and is metered as
  `review_adjudicate` under `job_id = request:<v7>`.
- During cutover, `api.dupezero.com` can send customer requests to either
  gateway. The Next.js gateway opens the org's key for its listed AI
  operations. The Rust gateway strips incoming credential override headers
  and resolves the stored key for the authorized org as described above.

## What #1717 built

The config studio's three assistants moved from the web app to er-server,
with their prompts ported verbatim into `er_ai::config_assist`:

| Operation | Role | Purpose metered | Returns |
|---|---|---|---|
| `POST …/config/explain` | viewer | `config_explain` | prose, or an `abstention` |
| `POST …/config/draft` | admin | `config_author` | the whole updated YAML, or `drafted: false` with the model's reason |
| `POST …/config/starter` | admin | `config_author` | a `blocking`/`comparisons`/`thresholds` fragment |

- **Nothing is stored.** The web routes store a draft as a draft version
  (`POST …/config/versions`), and merge a starter over the published config
  first, as they did; publishing stays a person's act on a diff.
- **A draft is checked with `er-config` itself**, not by key-sniffing: a
  document that would fail at publish comes back as a 502 with the loader's
  reason. A starter may name only blocks it is allowed and attributes the
  sources map; blocking expressions are left to the publish-time analyser.
- These operations return 409 with AI off and 503 when the required
  credential is unavailable. Each uses the shared interactive key selection.
  Fixup `0011_ai_usage_purposes_config` widened `ai_usage_records.purpose`.

## What #1696 moved

The web app's direct model calls moved to er-server, one child at a time,
each with its prompt ported verbatim into `er-ai` and the TypeScript copy
deleted:

| Use | er-server operation | Purpose metered | Child |
|---|---|---|---|
| A pair's recommendation, single and bulk | `POST …/reviews/{review_id}/recommend` | `review_adjudicate` | #1716 |
| Explain a rule, draft a change, propose a starter | `POST …/config/{explain,draft,starter}` | `config_explain`, `config_author` | #1717 |
| The profile narrative | `POST …/profile/explain` | `profile_narrative` | #1718 |
| Record enrichment | `POST …/golden-records/{entity_id}/enrich` | `enrich` | #1718 |

- **One meter** (#1715): `GET /v1/orgs/{org}/ai-usage` sums er-server's
  calls per purpose, and the usage panel shows them beside the web app's own
  events, folding the retired web kinds into the purpose that replaced them.
- **The web routes keep their shapes.** Each checks the session and the org's
  AI settings as before, forwards with the org's sealed key when it brought
  its own (`aiKey` → `x-er-ai-key`), and answers its screen as it did.
- **Data boundaries are unchanged.** The narrative is built server-side from
  the profile read with values redacted, then reduced to an allowlist
  (`profile_narrative::narratable`); enrichment sends exactly one record's
  enrichable fields.
- **What stays in the web app:** the interactive assistant chat (streaming,
  tool use, E32's generated UI), by #1611's decision. It is metered there as
  `ai_assistant`.

## What the prototype proves

`er-ai`'s tests run the adjudication call end to end against a local mock of
the Messages API (and, since #1812, er-server's `tests/bedrock.rs` runs the
real Bedrock SDK, SigV4 included, against a local mock of the runtime
endpoint): the request carries the model, the effort, the JSON schema,
the API version and the key header; a well-formed answer parses into a
verdict; a refusal, a truncated answer, an out-of-allowlist verdict and a
malformed body each become a typed outcome rather than a verdict. Calling it
from a dispatcher job — the network egress and the secret in the task pod —
is the first step of #1613, where it can be observed on er-dev.
