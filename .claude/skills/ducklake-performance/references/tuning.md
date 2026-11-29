# Storage and tuning rules

## Contents

- Check the installed version first
- Storage boundaries: three different things
- Sorted insertion
- Partitioning
- Partitioning plus ordering
- Other candidates before more threads
- Budget each subsystem independently
- Primary references

## Check the installed version first

The workspace pins `duckdb` with an `=` pin, and the DuckLake extension's
supported syntax and automatic maintenance vary by version. So:

- Get the current pin from the rust-conventions skill's generated crate map, or
  from `rust/Cargo.toml` directly.
- Probe the baked extension's capabilities before proposing SQL that depends on
  a feature.
- **Never download an extension or a model during a benchmark or a production
  run.** It perturbs the measurement and it fails closed when the registry is
  unreachable. Extensions are baked into the image.

External deployment defaults from managed DuckDB vendors are context, not
settings to copy.

## Storage boundaries: three different things

Keep these distinct in any recommendation. Conflating them is the most common
error, because advice written for one is often wrong for another.

**1. DuckLake tables** — Parquet data with a SQL catalog.

- **Ordinary DuckDB ART indexes are unsupported.** `CREATE INDEX` is rejected.
  **Do not propose an ART index on a DuckLake table.**
- The read mechanisms that *do* apply are partition and file statistics, and
  Parquet row-group min/max pruning.
- DuckLake's internal catalog indexes are a separate topic. Do not modify the
  DuckLake-managed catalog schema without upgrade-safe guidance and
  catalog-side evidence.

**2. Local DuckDB scratch tables** — the native temp catalog where every
`__dedupe__*` intermediate lives.

- These have zone maps, and an ART index **is** a candidate here for selective
  point lookups — but only if the actual plan can use it.
- Index creation costs time, memory and writes. Broad scans and joins do not
  automatically benefit.

**3. The catalog database** (Postgres in deployment).

- Catalog optimization needs **catalog-side evidence**. Native DuckDB profile
  timings, where available, do not measure the catalog's query plans.

## Paging active match scores at ten million edges

On DuckDB 2.0.1 and a local DuckLake, sorting by entity kept a 50-entity page
under 8 ms across the measured sizes. Sorting by record keys kept an unfiltered
50-edge page under 23 ms. A probability-sorted copy still read five million
candidates to return 50 uncertain edges when half of the scores tied at the
decision threshold. These layouts alone do not bound all three reads by page
size. The production queries continue to read the pinned score and membership
snapshots.

Median milliseconds from eight unprofiled, alternating control/candidate
pairs after warming each query. Each pair returned identical ordered rows.
The group page returned 500 edges. Filtered key pages can return fewer than 50.

| Read and candidate layout | 2M baseline → candidate | 8M | 10M |
|---|---:|---:|---:|
| Within groups, within-entity edges ordered by entity and both keys | 50.5 → 5.9 | 173.5 → 6.2 | 230.4 → 7.3 |
| Active page, ordered by both record keys | 82.7 → 20.0 | 250.4 → 21.9 | 297.9 → 22.4 |
| Uncertain page, nearest 50 on either side of threshold in probability order | 75.5 → 41.2 | 284.8 → 126.4 | 278.4 → 127.3 |
| Active page, key order with minimum probability 0.99999 | 38.7 → 24.2 | 184.2 → 79.5 | 138.6 → 68.4 |

**Dataset and query shape.** Each synthetic group had five members and all ten
distinct edges. Modular permutations scattered group members across the record
key space and edges across input order. Uniform scores used a deterministic
hash on a one-million-point grid. Both sides used one immutable dataset,
two threads and a 2 GiB engine limit. Controls used the checked-in
`entities/match_score/read/{within_groups,active_page,uncertain_page}.sql`
with a 50-row limit for edge pages, a group page at 40% of the group range and
a keyset at its midpoint. The uncertainty threshold was 0.50 and the permitted
band was [0.20, 0.80]. Setup, validation and JSON profiling ran outside timing.

**Tied scores.** Starting with a ±0.000005 probability window and doubling it
until 50 rows qualified produced the same ordered uncertainty page in 38.2,
14.2 and 14.2 ms on the uniform data. On a second dataset half the edges had
probability exactly 0.50. Even the smallest window then admitted essentially
the entire tied set. Separate DuckLake scan profiles reported 999,741 and
5,001,078 rows scanned at 2M and 10M, with 50 output rows each. Median latency
grew from 34.6 to 120.7 ms. An equality seek with a record-key cursor inside
each tied probability would be a distinct design to measure.

**Write and retention costs.** At 10M, active Parquet data occupied 218.1 MB.
The entity, key and probability copies added 144.3, 131.7 and 147.8 MB
respectively. Their initial local builds took 6.3, 2.4 and 2.5 seconds.
Incremental write costs and remote object-store timings remain unmeasured.
A maintained entity projection would have to update both sides of a reassignment,
expire inactive edges and remain consistent with historical membership snapshots.
A selective probability filter on key-ordered pages still crossed many unrelated
keys. Deployment needs measurements for those writes and a query plan for tied
scores and selective filters before claiming a page-size read bound.

[Score page investigation and acceptance criteria](https://github.com/athvin/entity-resolution-engine/issues/1440)

## Sorted insertion

Placing similar values in the same row group narrows min/max ranges, which
improves both pruning and compression. It does **not** require or create an ART
index.

- An `ORDER BY` aligned with the filters queries actually use may help.
- Ordering a whole table for a broad join may simply add sort and spill cost.
- Multiple sort columns primarily favour predicates on the **leading** key.
- Later incremental files weaken clustering over time, so a benefit measured
  right after a full write is an optimistic reading.
- **Do not assume `ORDER BY` survives every writer.** Inspect output footers
  and the actual scan pruning rather than trusting the write path.

## Partitioning

Partitioning helps **only** when predicates prune partitions or files.

- Avoid high-cardinality record or entity keys. The result is a very large
  number of tiny files, and per-file overhead costs more than the scan saved.
- Changes apply to **new writes**. Rewriting existing files is a separate
  decision with its own cost.
- Supported DuckLake sorted-table syntax and automatic maintenance vary by
  extension version — check before proposing.

## Partitioning plus ordering

The combination is often the right answer: partition on the coarse filter,
order within the partition on the selective one.

Because the arms interact, a layout proposal must measure **four** arms:

```
baseline │ ordering alone │ partitioning alone │ both
```

and must include, for each: full-load write cost, incremental deletes and
updates, files opened, bytes read, sort spill, compaction, and total time.

Reporting only the read improvement is how a layout change ships and then
makes the incremental workload slower.

## Other candidates before more threads

Investigate these before raising thread or memory limits — they are usually the
larger win and they do not trade memory for speed:

- repeated lake scans or CTEs that could be materialized once,
- over-wide projections (the no-`SELECT *` rule exists partly for this),
- join fan-out,
- premature materialization between stages.

Prototype a set-based DuckDB transformation in bounded scratch state and compare
semantic outputs before adopting it.

**Hard limits on what a speed change may do:** do not cross tenant or
writer-lock boundaries, and do not alter blocking, model or TF generations to
gain speed. The INV-SCORE rule those limits enforce is stated in the skill body,
and the invariant itself belongs to the er-matching skill.

## Budget each subsystem independently

DuckDB, the catalog and the object store have separate budgets. Mixing them
produces a total that explains nothing.

One counter-intuitive consequence worth knowing: **increasing threads can
increase total memory use and spill**, because each thread holds concurrent
buffers — so a thread increase can exceed the container's memory limit even
with `memory_limit` set, since that limit governs DuckDB's own accounting and
not the container's.

## Primary references

- [DuckDB profiling](https://duckdb.org/docs/current/dev/profiling)
- [DuckDB profiling metrics](https://duckdb.org/docs/current/dev/metrics)
- [DuckDB performance overview](https://duckdb.org/docs/lts/guides/performance/overview)
- [DuckDB indexing and ordered data](https://duckdb.org/docs/current/guides/performance/indexing)
- [DuckLake unsupported features](https://ducklake.select/docs/stable/duckdb/unsupported_features)
- [DuckLake partitioning](https://ducklake.select/docs/stable/duckdb/advanced_features/partitioning)
- [DuckLake sorted tables](https://ducklake.select/docs/stable/duckdb/advanced_features/sorted_tables)
- [DuckLake logging](https://ducklake.select/docs/stable/duckdb/advanced_features/logging)

Verify every knob against the installed DuckDB version and this repo's own
session options (`SessionOptions` in `dedupe-core`), not against the docs'
defaults.
