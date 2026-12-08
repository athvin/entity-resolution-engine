# Handlers, state, and the read path

## Contents

- `AppState`, field by field
- Browser sessions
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

Browser session lookup and logout share a bounded pool on the state. The other
Postgres handlers open a connection for each request so audit actors stay isolated.

## Browser sessions

The private listener accepts `GET` and `DELETE /internal/web/session` from
the BFF with the existing opaque token in a `Session` authorization header.
The customer listener excludes this route. Browser membership mutations use
the same identity query inside their write transaction. The session ID stays
inside the server boundary for audit and account operations.

Session resolution hashes the token, checks the account and expiry, and
returns the user's memberships and any active impersonation. After an hour
of inactivity an ordinary session slides to 30 days from the read. A fixed
session updates its last-seen time and keeps its original deadline. Staff
access derived from the Google domain requires a fixed session. Logout deletes
the record shared by both deployment colours.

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
  - PostgreSQL catalogs (`postgres:` and `ducklake:postgres:`) can stay
    attached between requests. For a DuckDB-file catalog, the serving session
    attaches during refresh, copies membership through the catalog, records
    the standardized data files, and detaches so writers can acquire the lock.
    A change in the catalog or WAL file stamp triggers another refresh. If the
    standardized corpus cannot be read directly from its files, the service
    remembers the refusal for that stamp and opens the lake per request.
- **Cached term frequencies.** The frozen TF tables are keyed by CSV path,
  model version and TF snapshot.
- **A blocking prefilter.** The corpus's `record_key` plus the columns the
  blocking rules read are cached in memory. A refresh indexes the
  precomputed keys for symmetric equality rules. Each probe looks up its
  non-null key values and scans for rules without a precomputed key. On the
  detached path, the candidate fetch uses file names and row numbers and can
  fall back to the full file list when a hit file lacks a required column.
  - Blocking already limited the comparisons to those pairs, and the TF tables
    are frozen, so the answer is unchanged.
  - A rule that explodes arrays disables the prefilter.
- **A one-source probe.** The probe is standardized with only its own source
  declared, rather than planning every source's SQL arm.
- **A staged probe standardization.** The normalizer generators in
  `er_std::sql` read some values many times (`null_semantics` reads its
  input twice, and `phone_e164` reads `phone` 38 times). The corpus
  standardization keeps that inline text (`Inline`, byte-identical). The probe
  uses `int_std_records_sql_staged`, which computes each repeated value once
  as a column of a lower projection (`Staged`). DuckDB re-plans a prepared
  statement that reads a table on every `EXECUTE` (`always_require_rebind`), so
  preparing it once would not have helped. A one-row standardization costs about
  the same to plan and run as its expression tree is large.
  `staged_standardization_equals_inline` holds both renderings to the same rows
  over every er-std golden input.
- **An in-memory corpus copy.** On each corpus change, the session copies the
  whole standardized corpus with its precomputed blocking keys into
  `__resolve_cache.main.corpus`, an `ATTACH ':memory:' … (COMPRESS)` database,
  and indexes the keys. A call's indexed lookups return its candidates' rows
  directly, so a warm call reads no Parquet on either path. The detached
  corpus view is registered once per listing.
  - Reading even one row from a Parquet file decodes its whole row group.
    p3live's candidates sat in several of its ~15 files, so #1515's file cache
    removed the EFS reads but not the decode: 123 ms of prefilter on one CPU.
    Filtering the copy by row id also scans every row group holding a
    candidate; only an index fetch avoids it.
  - At 780k records the copy holds 215 MiB compressed (531 MiB as a temp
    table) and takes about 2.4 s to build locally, once per corpus change. It
    logs `resolve corpus cached` with its rows and memory.
- **Nothing left behind.** Each call drops the views and scored tables it
  created. Without this, a kept session grew by three of each, about 400 KB,
  on every call.
  `a_warm_detached_resolve_reads_no_file_and_standardizes_each_field_once`
  asserts all three from DuckDB's own query and file-system logs, including
  that a warm call runs no `read_parquet`.
- **One Postgres connection per request.** The route opts in with a
  `ReuseKeyAuth` layer. The key extractor then keeps its connection and the
  org row it already read (`KeyAuth`), and the handler reuses both instead of
  reconnecting over TLS and re-reading the org by name. Other routes still drop
  the authenticating connection at once.
- **Where the time goes.** `resolve request timings` logs `auth_ms` (the key
  check, connection included), `lookup_ms` (the dataset read) and
  `blocking_ms`. `resolve timings` adds `setup_ms` (before its own clock
  starts) and the prefilter's `prefilter_keys_ms` and `prefilter_lookup_ms`.

Measured locally by `resolve_latency_at_scale`, an ignored er-cli test, at
519,984 synthetic records with distinct blocking keys. The machine was loaded,
so expect ±50 ms between runs.

| Path | p50 | p95 |
|---|---|---|
| before (full corpus per call) | 1414 ms | 1639 ms |
| prefilter only | 1029 ms | 1204 ms |
| cached session (prefilter + key cache + TF cache + one-source probe) | 295 ms | 340 ms |

The test checks each cached answer against the lake resolve.

**er-dev wall latency.** The `p3live/default` benchmark sent five warm-up calls
and timed the next 55 through a port-forward to the one-CPU web API pod,
with about 520,000 standardized person records. Each row is a separate pass.
[Original measurement and later passes](https://github.com/athvin/entity-resolution-engine/issues/1429#issuecomment-7277217773)

| Build | Wall p50 | Wall p95 |
| --- | ---: | ---: |
| Original baseline (#1365) | 2,092 ms | 2,199 ms |
| Catalog detection (#1482) | 1,660 ms | 2,015 ms |
| Per-session dictionary seeding (#1493) | 1,674 ms | 2,112 ms |
| Detached session (#1503) | 1,164 ms | 1,447 ms |
| Precomputed keys and candidate rows (#1506) | 817 ms | 972 ms |

After restricting the read to candidate files (#1509), the next er-dev pass
reported a **306 ms median prefilter** inside a **597 ms median server
resolve**, with 46 candidates. The indexed lookup (#1512) subsequently
measured 142 ms p50 and 155 ms p95 on a local single-thread, 520k-record
benchmark. The er-dev rollout of that revision rolled back after its tenant
migration job timed out. To evaluate the 300 ms wall p95 target, verify the
serving revision and repeat the same 55-call pass on er-dev.
[Server phase measurements](https://github.com/athvin/entity-resolution-engine/issues/1510) ·
[Indexed local benchmark](https://github.com/athvin/entity-resolution-engine/pull/1512) ·
[Dev rollout](https://github.com/athvin/entity-resolution-engine/actions/runs/46495689124/job/142142167110)

The 2026-12-02 er-dev pass on that build (`f3cb5ede`, 779,861 records) measured
a server p50 of 411 ms. Of that, `standardize_ms` was 227 ms and
`prefilter_ms` was 138 ms. p3live is served by the detached path, so neither
stage touched a catalog. Standardize was CPU spent planning and evaluating the
inlined normalizer copies. By elimination, prefilter was the candidate fetch
from Parquet on EFS. The rest of the prefilter is in-memory work that takes
about 3 ms locally, and locally the fetch itself takes about 2 ms.
[Live pass](https://github.com/athvin/entity-resolution-engine/issues/1429#issuecomment-7335390797)

The staged probe and the warm file cache, measured locally by
`resolve_latency_at_scale` at 779,999 records on one thread (per-phase p50 /
p95):

| Phase | Before | After |
|---|---|---|
| `standardize_ms` | 85.5 / 88.2 | 11.7 / 12.3 |
| `prefilter_ms` | 5.4 / 5.8 | 4.6 / 4.7 |
| `prepare_ms` | 5.2 / 5.4 | 5.1 / 5.4 |
| `predict_ms` | 38.0 / 39.1 | 38.1 / 39.3 |
| `select_ms` | 3.8 / 4.0 | 4.2 / 4.8 |
| end-to-end call | 141 / 144 | 64 / 66 |

The local prefilter barely moves because a local SSD makes the fetch cheap.
The cache targets EFS, where the fetch cost 138 ms. A warm call now opens no
corpus file, which the guard test proves locally. The er-dev re-measurement
that confirms the saving belongs to #1429.

The er-dev pass on that build (`a1dd29d5`) confirmed standardize at 28.3 ms.
The prefilter only fell to 123 ms p50, which was the row-group decode
described above. `resolve_latency_at_scale` now writes its corpus in 15 files
with the probe's matches planted in several (`ER_RESOLVE_FILES`). On that
shape, local, one thread, p50 / p95 in ms:

| Phase | Before (`a1dd29d5`) | After |
|---|---|---|
| `prefilter_ms` | 25.2 / 25.9 | 8.1 / 9.2 |
| of which the candidate fetch | 21.1 / 21.7 | 6.0 / 6.8 |
| end-to-end call | 87 / 90 | 69 / 73 |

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
