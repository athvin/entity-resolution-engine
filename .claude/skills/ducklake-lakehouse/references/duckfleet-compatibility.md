# DuckFleet compatibility qualification — #1128 / #1169 / #1553

Decision: **go for interchangeable execution of the qualified read and account
golden-task envelope on DuckDB 2.0.1**, re-measured at upstream `d3a2ec72` by
#1553. This replaces #1128's engine-mismatch no-go; it is not a production
rollout or a claim that every pipeline path is remote. Full API workflow,
economics and remaining-path qualification remain #1134 and #1170.

## Contents

- [Reproduce](#reproduce)
- [Assessed version matrix](#assessed-version-matrix)
- [What passed](#what-passed)
- [Requalification at d3a2ec72](#requalification-at-d3a2ec72)
- [Adoption boundaries](#adoption-boundaries)

## Reproduce

From the repository root, with Docker and `uv` (each runner pins Python 3.12
through `uv run --no-project`, so no host interpreter or virtualenv is needed):

```sh
make check-duckfleet-compat
bash scripts/duckfleet/run-isolation.sh
make check-duckfleet-reads
make check-duckfleet-task
```

Each runner checks out the exact upstream revision embedded in its script,
creates unique Compose resources, runs the actual Rust worker/adapter, and
removes only its own containers/volumes. The Python packages are discovery-only;
the product and dbt runtime remain Rust. Do not point the clients at an existing
deployment. `artifacts/duckfleet/compatibility.json` is the machine-readable
result; a missing or failed probe prevents `go`.

The compatibility client runs in a digest-pinned `python:3.12-slim` container on
the Compose network, never on the host. Scores are compared bit-for-bit, and libm
differs between operating systems. A macOS 2.0.1 baseline differed from the Linux
worker by one ULP in `match_probability`, while a linux_arm64 baseline is
identical. `baseline_platform_matches_remote` refuses a baseline whose DuckDB
platform (`PRAGMA platform`) differs from the worker's, so an `osx_arm64` run
cannot produce `go`.

## Assessed version matrix

| Component | ER baseline | Qualified DuckFleet |
|---|---|---|
| Source | `f4c401d3` (main when #1553 ran) | `d3a2ec72394b7c26c41daac1954e0608a8ecbffb` |
| DuckDB | 2.0.1 (`duckdb` crate `=1.20001.0`) | 2.0.1 (`duckdb` crate `=1.20001.0`) |
| Rust Arrow major | 60 | 60 |
| DuckLake catalog | 1.0, no automatic migration | 1.0, no automatic migration |
| Discovery decode | Python DuckDB 2.0.1, PyArrow 23.0.1, linux_arm64 (glibc 2.41) | HTTP Arrow IPC from the actual Rust worker, linux_arm64 |

The report records fixture SHA-256s and the image's extension bundle: name,
version and install path, as printed by `duckfleet-server --extension-bundle` in
its `engine-security` role. Worker SQL cannot read the extension directory, so
`duckdb_extensions()` is refused remotely. The worker re-verifies the same pins
at boot and refuses to start on a mismatch. The baseline
wheel identifies the released engine but is not a substitute for the bundled
Rust build or `make check`.

## What passed

- All 58 distinct floating-point fixture values retain their exact bits through
  JSON binding and Arrow. BIGINT, quoted text, DECIMAL, date, microsecond
  timestamp, boolean and null values also preserve their Arrow types.
- Captured prediction stages 05–07 produce 1,841 results on both engines and
  match the existing golden tolerances. The observed cross-build maximum deltas
  are **bit-for-bit identical** from the same-platform baseline (SHA-256
  `c97212274f86…`, zero delta), and each backend is byte-identical on rerun. #1178
  briefly held this to a `1e-12` tolerance after a macOS baseline showed
  `6.9e-18`; #1179 restored exact equality once the difference was traced to the
  baseline's platform.
- A fresh local DuckLake 1.0 catalog preserves snapshot, commit, rollback and
  read-only behavior. On the worker, the same snapshot, commit and rollback
  checks run in a throwaway schema of the worker's own PostgreSQL-metadata
  `lake`, which reports catalog version 1.0. Worker SQL may not attach a
  catalog, and the probe confirms a foreign attach is refused by configuration,
  so a read-only re-attach cannot be exercised remotely. Startup and probe
  attachments use `DUCKLAKE_VERSION '1.0'`; no `AUTOMATIC_MIGRATION` is enabled.
- The measured 2.0.1 expression contract passes: partial regex matching,
  factorial before multiplication (`3! * 2 = 12`), binary literals as `BLOB`,
  `preserve_identifier_case = preserve_case`, JSON extraction returning `NULL`,
  `/` by zero returning infinity, and `%` by zero raising an error. No legacy SQL
  compatibility bridge is enabled. pgwire nested/binary results require an
  explicit `VARCHAR` cast; the generated ER reads use scalar Arrow results.
- A 61-second statement deadline is accepted within the bounded task policy.
  Exactly 100,000 rows return successfully; 100,001 is refused explicitly rather
  than truncated. Interactive results also retain the 16-MiB bound; durable jobs
  carry larger results through scoped artifacts.
- Three independent Compose deployments reject every cross-dataset credential,
  write, history access and session read/delete. Catalog and lake-object
  sentinels stay independent, a worker write outside the lake is refused by
  configuration, and history contains no cross-dataset credentials.
- The generated read preserves filtered/keyset snapshots, visibility after a
  later update, typed nulls, temporary state, rollback, SQL-error recovery,
  cancellation and explicit close. The worker ends with zero sessions and active
  queries.
- The account golden task matches embedded output and rerun results: 4 golden
  records, 16 lineage rows, 3 matching scores, and 26 correlated remote
  statements at `d3a2ec72` (#1169 recorded 10 at `778dbe02`). Concurrent writers
  are excluded and an undersized placement fails.
- Both COMMIT faults reconcile correctly: a lost reply after the commit landed
  yields exactly one receipt and `committed`; an unsent COMMIT yields no receipt
  and `rolled_back`. No uncertain write is replayed.

Retained evidence is in `duckfleet-compatibility-evidence.json`,
`duckfleet-read-evidence.json`, `duckfleet-task-evidence.json` and
`security/references/duckfleet-isolation-evidence.json`.

## Requalification at d3a2ec72

#1553 moved every harness from `778dbe02` to `d3a2ec72`, 413 upstream commits
later. That range includes the release-profile server image and a worker-SQL
lockdown. The worker sets `allowed_directories` to its own `lake`, private import
staging, spill and profile output, then `enable_external_access=false`, which
DuckDB cannot re-enable while running. A filesystem read, an object write
outside the lake, an external HTTP read and a catalog `ATTACH` are each refused
with "disabled by configuration".

ER's product paths needed no change. The generated read, the account golden
task and both COMMIT faults pass unmodified. The scores are bit-identical to
#1169's: 1,841 rows with the same SHA-256 `c97212274f86…`.

Three probes used SQL the lockdown now refuses, and were adapted to the
lockdown rather than weakened:

| Probe | At `778dbe02` | At `d3a2ec72` |
|---|---|---|
| Extension inventory | `duckdb_extensions()` over worker SQL | the image's `--extension-bundle`, re-verified by the worker at boot |
| Remote lake semantics | `ATTACH` a fresh Postgres-metadata catalog | a throwaway schema in the worker's own `lake`, plus an asserted attach refusal |
| Isolation object sentinel | `COPY` to `s3://…/artifacts/` and read it back | the sentinel table's own lake data file, plus an asserted out-of-lake write refusal |

Two consequences reach beyond the harnesses:

- **The artifact transfer contract no longer runs on a worker.** It relies on
  workers reading sealed `s3://` objects and writing exports to an attempt
  staging key (`duckfleet-artifacts.md`). Nothing in the
  product dispatches it today; only the `artifact-proof` example does. Adopting
  it remotely now means upstream's `duckfleet export` / import-staging path.
- **The external-I/O deadline measurement cannot be repeated.** Its subject, a
  slow HTTP CSV read from worker SQL, is refused. Upstream's own
  `ops.sh test-long-deadline` fails at `d3a2ec72` for that reason
  (athvin/duck-fleet#375). The
  `deadline` block in `duckfleet-task-evidence.json` keeps its `778dbe02`
  revision. Statement-deadline admission above 60 seconds still passes here
  (`long_task_deadline_admission`).

All four runners now need only Docker and `uv`. Each pins Python 3.12 through
`uv run --no-project`, and the bit-exact baseline still runs in its
digest-pinned Linux container.

## Adoption boundaries

The go decision covers the evidence above only. Production adoption still needs
#1134's customer-scoped API workflow, provision/upgrade/retention checks,
performance and cost measurements, monitoring, ownership and rollback rehearsal.
#1170 must mark every other pipeline/training/read path as remote with parity or
explicitly refused; no silent skip is allowed. AWS bucket policy, production
projected-secret inspection and production identity access remain rollout gates,
not facts established by Compose.

Catalog format and application schema have different owners. Keep automatic
catalog migration disabled and test any deliberate format change on a disposable
copy. A new worker binary or successful SQL request does not authorize a catalog
upgrade. Local proofs do not establish live AWS IAM, EKS NetworkPolicy, hostile
multitenancy, provider cost or every nested/extension type.

The earlier #1128 assessment failed floating-point transport, used different
engine/catalog versions and correctly returned no-go. Upstream PR #117 fixed the
float parser; #1168/#150 then put ER and DuckFleet on the same released engine.
This ticket re-measured the combination rather than carrying that decision
forward.
