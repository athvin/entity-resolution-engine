# API launch readiness

What #1013 established about issuing the first external production key for the
configurable deduplication API, and what is still owed. The executable proof is
`rust/crates/er-server/tests/pg_launch_proof.rs`: one tenant, its own admin key and the public Rust router. Onboarding and fixture allowance
changes use the private operator router. The customer flow runs through
configuration, ingestion, resolution and result reads without a web server.

## Contents

- What the proof exercises
- Supported boundaries
- Recovery: each failure and its call
- Owed before the first external production key
- Person × account support

## What the proof exercises

| Workflow step | Public operations | Failure cases covered |
|---|---|---|
| Onboard | `POST /v1/orgs` (operator, once) → the tenant's admin key | — |
| Create a dataset | `POST …/datasets` (admin) → `dataset_provision` job → `active` | provisioning dataset refuses publish (409) |
| Configure | `POST …/config/validate`, `…/config/versions`, `…/publish` | unknown mapping attribute reported before any version exists |
| Deliver | `records/ingest` (JSON, `Idempotency-Key`), `imports` (CSV), `uploads` (resumable) | retries return the same run with `Idempotent-Replayed: true`; undeclared column 422; unreadable file fails as a **run** with `error_class` |
| Follow | `GET …/imports`, `…/jobs`, `…/jobs/{id}` | — |
| Read | `duplicates` (paged to the end), `golden-records` (Arrow), `golden-records/{id}` (lineage), `exports` golden + lineage | export rows equal the live read; lineage equals every delivered record |
| Review | steward key minted by the admin; `reviews`, `reviews/bulk-resolve` (`no_match`, `apply_now`), `records/unmatch`, `runs/{id}/entity-events`, `tags` + `tags/{id}/apply` + `taggings` | the rejected review reads resolved; the unmatched record leaves its group |
| Usage | `GET /v1/orgs/{org}/usage`, operator `PATCH /v1/orgs/{org}/allowance` | redeliveries and retries add no records; a delivery at the limit is 402 while reads continue; the public gateway omits the allowance operation (404), and the private handler requires an operator (403 for a tenant key) |
| Isolation | — | another org: 404; another dataset's job or upload: 404 |

Other failure surfaces are pinned by their own tests rather than repeated here:
invalid configuration (`pg_dataset_config`), duplicate and conflicting
deliveries (`pg_delivery_replay`), interrupted bulk transfer (`pg_bulk_upload`),
export scoping (`pg_exports`).


**What a generated client sees (#1333).** Every operation's error statuses
are in the contract, each with the `{detail}` body. So are the headers it
reads or sets: `Idempotency-Key` on `records/ingest` and `imports`, and
`Idempotent-Replayed` on their success. Both are derived from the handler
source in `er-api-spec` (`operations/errors.rs`), following local helpers
such as `guard` and `idempotency_key`, so a status a handler gains reaches the
contract with no hand-kept list. A handler taking `Principal` declares 401.
The derivation over-approximates: a helper's every status counts.

## Supported boundaries

- **Entity types:** `person` and `account`, fixed per dataset, through the
  canonical attributes the docs page lists. Arbitrary schemas and a third entity
  model are **not** planned until a customer needs one (#547's decision); what
  each stage supports per type is the matrix below.
- **Online resolve** (`POST …/resolve`): one record per call, 413 above 32 KiB
  serialized (64 KiB body). Resolve calls do **not** count toward the record
  allowance, because they write nothing; if request metering arrives, resolve is a
  per-call candidate. Measured on er-dev at about 520k standardized records:
  p50 2.09 s, p95 2.20 s (#1365). That is per-request corpus setup, owned by
  #1429.
- **Size:** 10,000 records per JSON push; one file import up to the deployment's
  import cap (256 MiB default); larger files through uploads — 64 MiB parts,
  10,000 parts, 24 h session.
- **Writeback:** none through the core API. Results are the product: duplicate
  groups, golden records, lineage and exports. Provider writeback is
  Salesforce-specific (#514).
- **Deletion:** `DELETE …/datasets/{ds}` (admin; not the default dataset) and
  `DELETE /v1/orgs/{org}` (operator; revokes every key at once) 404 the target
  immediately and drop its lake, data and files after a grace period
  (`ER_PURGE_GRACE_HOURS`, default seven days) — `pg_purge` (#544). On the
  deployed platform the purge job still needs the provisioning profile and a
  lake delete grant (#1380).

## Recovery: each failure and its call (#530)

Every path is under `/v1/orgs/{org}/datasets/{ds}`. **A bad config is rolled
back by republishing an earlier version**; there is no restore to a prior
snapshot without recompute, by decision. A republish is classified and rebuilt
like any publish, and `pg_config_rollback` proves it returns the earlier
version's duplicate groups exactly. (Until #530 it silently did not: the
rebuild's idempotency key named only the version, so a republish got its first
publish's finished job back and ran nothing.)

| Failure | Recovery |
|---|---|
| A published config made results worse | `POST …/config/versions/{earlier}/publish` |
| A job failed | read why: `GET …/jobs/{job_id}/tasks` (`error_detail`, `error_class`, `exit_code`); then `POST …/jobs/{job_id}/resume` |
| One task failed and its inputs are now fixed | `POST …/jobs/{job_id}/tasks/{task_id}/clear` re-runs it and everything downstream |
| A job should not finish | `POST …/jobs/{job_id}/cancel` |
| A delivery may have been sent twice | resend with the same `Idempotency-Key`; the reply says `Idempotent-Replayed` |
| Two entities were wrongly merged | `POST …/golden-records/{entity_id}/unmerge`, or `POST …/records/unmatch` for one record |
| A steward assertion forced a wrong merge or split | `DELETE …/assertions/{assertion_id}` |
| A record was deleted by mistake | `POST …/records/undelete` |
| Compare with what an earlier run said | `?snapshot=` on `GET …/duplicates` and `GET …/golden-records`, from a run's `snapshot` |

How far back `?snapshot=` reaches is bounded by snapshot expiry.

## Owed before the first external production key

The contract gates are done: deployed-contract compatibility (#658), key
revocation and role ceilings (#866), the security regression pass (#868).
Still open, each owned by its ticket:

- [x] usage policy and its enforcement — #518: connected records, an operator-set `record_allowance`, 402 on deliveries at the limit, `GET /v1/orgs/{org}/usage`
- [ ] alarms reach a human (confirmed SNS subscriber) — #1056
- [ ] production mail through SES — #943, then the login probe #938
- [ ] WAF body-inspecting groups in BLOCK — #951
- [x] dispatcher resources verified under load — #820 (#1353: 8.5 MiB peak working set; a mid-ingest restart recovered in 4 s)
- [x] public-repo disclosure review — #632 (#1359: accepted as published; fork PRs build without secrets)

## Person × account support (#547)

Audited 2026-11-28 by reading every stage's branch on `entity_type` and the
tests that cover it. **Red cells are tickets**, and a cell turns green only
when its ticket lands with an account test. Account data lives in the `acct_*`
standardized and golden relations; membership, scores, entities and events are
shared.

| Stage | Person | Account | Owner |
|---|---|---|---|
| config validate / publish | ✓ | ✓ — type fixed at dataset create (#1266) | — |
| ingest | ✓ | ✓ | — |
| standardize | ✓ | ✓ | — |
| match, full | ✓ | ✓ — own scale, 44 bits (#663) | — |
| match, incremental | ✓ | untested | #1372 |
| reconcile / clustering | ✓ | ✓ | — |
| golden / survivorship | ✓ | ✓ except overrides | #1370 |
| correction pass | ✓ | untested; inherits the override gap | #1370, #1372 |
| resolve (`POST …/resolve`) | ✓ HTTP-tested | ✓ (#529) | — |
| golden-records list / detail, duplicates | ✓ | ✓ library-tested; HTTP untested | #1372 |
| records, review merge-group | ✓ | ✗ 503 | #1366 |
| metrics, data-quality | ✓ | ✗ 503, person completeness columns | #1367 |
| match-preview, blocking-estimate | ✓ | ✗ person corpus only | #1368 |
| merge-preview | ✓ | ✓ | — |
| entity links, entity events | ✓ | ✓ (shared tables) | — |
| exports (job) | ✓ | ✗ type read from an env key nothing sets | #1371 |
| profile (job) | ✓ | ✗ same cause; CLI arm untested | #1371, #1372 |
| train | ✓ | ✗ silently no-ops | #1369 |
| `er doctor` | ✓ | ✓ (#664) | — |

The pattern every fix follows already exists: choose the relation from
`config.entity_type` (or `dataset.entity_type` on a read), as standardize,
resolve and `connected_records` do. A hardcoded `int_std_records` or
`golden_records` with no account arm is the bug shape to grep for.
