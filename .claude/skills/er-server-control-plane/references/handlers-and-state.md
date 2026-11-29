# Handlers, state, and the read path

## Contents

- `AppState`, field by field
- Handler conventions
- The scope-safe lookup
- The read path: snapshots and cursors
- Online resolve: a cached session per dataset
- Config publish is an analysis step
- Request-body limits
- What is deliberately not ported

## `AppState`, field by field

| Field | Role |
|---|---|
| `operator_token` | the cross-org admin bearer. **Empty disables operator auth** |
| `store` | the in-memory `JobStore`, used when there is no DSN |
| `dsn` | `Some` selects the Postgres queue; `None` the in-memory store |
| `mail` | outbound email; defaults to `Mailer::off` |
| `max_import_bytes` | the import body cap, defaulting to `DEFAULT_MAX_IMPORT_BYTES` |

Two defaults are load-bearing for testability:

- `mail` defaulting to off is why the network-free unit tests can build a state
  without configuring a backend — `POST /v1/email` then answers 503, exactly as
  an unconfigured environment does. The test and production behaviours agree
  rather than diverging behind a mock.
- `operator_token` being empty disabling operator auth means a test can
  construct a state with no cross-org escape hatch at all.

Note what is **not** here: there is no connection pool, because handlers
connect per request.

## Handler conventions

- Return `impl IntoResponse`; build `(StatusCode, Json(json!({"detail": …})))`
  inline. There is no central error type — see the SKILL body.
- Take `State<AppState>` and the path/query extractors; resolve the principal
  and call `guard` before doing anything else.
- Request and config DTOs carry `#[serde(deny_unknown_fields)]`. This is the
  mass-assignment defence: without it, a client can send fields the struct does
  not declare and they are silently ignored, which hides typos and makes a
  future field addition a silent behaviour change. Add it to every new DTO.

## The scope-safe lookup

`org_or_404` and `dataset_or_404` are the helpers to use rather than
hand-rolling a fetch-then-check. Each resolves its row and returns the standard
scope-safe 404 when absent, which keeps the "absent" and "not yours" cases
indistinguishable from outside.

`org_or_404` is only the first half for a dataset-scoped route. The full chain
the SKILL body mandates is `guard` → `org_or_404` → `dataset_or_404` →
`refuse_unless_active_dataset`; a handler that stops at `org_or_404` has
checked the org boundary and left the dataset unscoped, which is how a read
returns another dataset's rows instead of a 404.

Child tables carry both `dataset_id` and the org's UUIDv7 as `org_id`. A
dataset-scoped read filters on `dataset_id`; the denormalized `org_id` is what
keeps the scope-safe lookup a single query instead of a join up to the org.

The 409 case is separate: a lifecycle transition (suspend/resume) returns 404
when the org is absent and **409 when it is not in the expected state**. Those
are different answers to different questions and should not be collapsed.

## The read path: snapshots and cursors

`read.rs` opens a lake **read-only** from the `env` of the row it was handed,
pins a snapshot (DuckLake time travel), and reads through generated statements.
For every dataset-scoped route that row is the DATASET: the call sites pass
`&d.env` from `dataset_or_404`, not `orgs.env`. The entry point is still named
`open_org_lake` — the name predates the dataset layer, so it is not evidence of
its scope.

A page is `{ items, snapshot, next_cursor }`. The cursor is an **opaque
base64url** of `{s: snapshot, k: last_key}` — the pinned snapshot plus the last
key emitted — so:

- Paging is **stable against a moving lake**. Page 2 reads the same snapshot
  page 1 did, so rows cannot shift between pages while a run is writing.
- It is keyset paging, not offset paging.

The coupling to remember: because a cursor holds a snapshot, **snapshot expiry
must outlive the longest-lived cursor.** Expiring history out from under a
paginated read breaks it, and the symptom looks like an intermittent reader
bug. See the ducklake-lakehouse skill.

Treat the cursor as opaque in clients. Its contents are an implementation
detail, and the base64 is not a security boundary — it is a "do not parse this"
signal.

## Online resolve: a cached session per dataset

`POST …/resolve` scores one record against the whole standardized corpus.
Before #1429 every call opened a lake session, read the term-frequency CSV,
and copied the entire corpus through `materialize_concat`. At about 520k
records that cost p50 2092 ms and p95 2199 ms on er-dev (#1365's
measurement).

What each call now does:

- **A long-lived session.** `resolve_blocking` keeps one session and its
  `er_cli::ResolveCache` per dataset lake env in `RESOLVE_SESSIONS`.
  - The key is the whole env, so a publish opens a fresh session.
  - A failed resolve drops its session.
  - Calls serialize per dataset.
  - This applies only over a `postgres:` catalog. A DuckDB-file catalog holds
    a process-wide lock, so a cached session would lock out the run that
    writes the lake ("open lake: database error"). Those lakes still open per
    request.
- **Cached term frequencies.** The frozen TF tables are keyed by CSV path,
  model version and TF snapshot.
- **A blocking prefilter.** The corpus's `record_key` plus the columns the
  blocking rules read are cached in memory, keyed by lake snapshot. Every rule,
  in both orientations, selects the records that can pair with the probe. Only
  those rows are read from the lake and scored.
  - Blocking already limited the comparisons to those pairs, and the TF tables
    are frozen, so the answer is unchanged.
  - A rule that explodes arrays disables the prefilter.
- **A one-source probe.** The probe is standardized with only its own source
  declared, rather than planning every source's SQL arm.

Measured locally by `resolve_latency_at_scale`, an ignored er-cli test, at
519,984 synthetic records with distinct blocking keys. The machine was loaded,
so expect ±50 ms between runs.

| Path | p50 | p95 |
|---|---|---|
| before (full corpus per call) | 1414 ms | 1639 ms |
| prefilter only | 1029 ms | 1204 ms |
| cached session (prefilter + key cache + TF cache + one-source probe) | 295 ms | 340 ms |

Answers are identical: the test checks every cached call against the uncached
first call. Re-measure on er-dev after a deploy with #1365's 55-call script.

## Config publish is an analysis step

`config_check.rs` runs before a config version goes live: it verifies that the
blocking and comparison definitions only reference columns the standardized
records table actually has for the config's entity type. A mistyped or
non-existent column is refused **at publish** rather than failing a tenant's
first run.

Two things to know about its scope:

- A blocking rule's `expr` is a **raw scalar SQL expression** over standardized
  columns, parsed to extract column references.
- The check is about *column references*. It is not a general safety analysis of
  the expression, so publish remains an authenticated code-execution surface
  gated by role — the security skill treats it that way, and so should you.

## Request-body limits

The import cap is enforced **twice**: as the route's body limit and again while
the multipart part streams. That is not redundancy — a declared body limit can
be evaded by a chunked upload that never declares a length, so the streaming
check is the one that actually bounds memory.

It is configurable so an operator can tighten it, with a default in the code.

## What is deliberately not ported

The crate documents its own gaps, and they are worth checking before assuming a
surface exists:

- The steward **write** surface — assertion create/delete, review resolve,
  unmerge, job resume — and merge-plans. These need the review / assertion /
  run-tracking data-plane stages that were removed with the Python
  implementation.
- OIDC BFF auth and the Kubernetes launcher, which are infrastructure-bound.
- The mailer is live but inert until an environment configures a backend.

When a frontend feature appears to need one of these, the work is backend-first.
Do not stub it in the BFF.
