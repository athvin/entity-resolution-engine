# SQL-derived Postgres index advice

`er-entity index-advice` is a read-only review aid. It reads the linted entity
catalog and declared SQL, then prints ordered Postgres B-tree candidates that
are not already covered by an unconditional declared index, primary key, or
natural-key prefix. It never connects to a database, edits an `entity.yaml`, or
claims that a candidate will improve performance.

From the repository root:

```sh
cd rust
cargo run -q -p er-entity-cli -- index-advice --root ..
cargo run -q -p er-entity-cli -- index-advice --root .. --json
```

Each candidate names its relation, ordered columns, supporting source
statements, and structural rationale. Equality columns come first, followed by
at most one range column and compatible `ORDER BY` columns. Repeated candidates
merge their sources. Output order is deterministic, so `--json` can be saved as
a review artifact or compared between revisions.

The advisor abstains when index semantics or column provenance are unclear:
OR branches, joins or mismatched relations, wrapped or computed columns,
pattern matching that needs an operator-class decision, leading wildcards,
mixed sort directions, explicit NULLS ordering, and unparseable SQL. An
abstention is a request for human analysis, not evidence that no index would
help. Statements without a supported predicate or ordering produce no candidate.

## Review and benchmark

A candidate is a hypothesis. Selectivity, storage cost, write amplification,
and query performance are empirical questions; row counts alone do not justify
acceptance.

1. Read every supporting statement and confirm that its predicate and ordering
   represent a real access path. Check existing indexes and decide whether a
   wider or reordered declaration would serve several queries better.
2. Capture the before plan with `EXPLAIN (ANALYZE, BUFFERS)` using the real
   parameterized query, realistic bind values, and representative data. Record
   the query, row counts, value distributions, NULL fraction where relevant,
   Postgres version, and relevant planner settings. Keep the data shape and
   statistics comparable between runs.
3. On a branch, add the candidate to the owning entity's `indexes:` declaration
   and regenerate. Apply that declaration only to an isolated, representative
   Postgres benchmark store with `er-entity migrate --apply`; the existing-table
   reconciler uses the online index path. Do not test by adding an ungoverned
   production index.
4. Run the same query and `EXPLAIN (ANALYZE, BUFFERS)` after the build. Record
   before/after plans, execution time, shared reads and hits, index size, and
   representative write cost. Repeat enough times to distinguish a stable
   change from cache warming or background load.
5. Accept only with measured evidence: retain the entity declaration and its
   regenerated artifacts together in the PR, and include the query, data shape,
   and before/after evidence in the review. Reject by removing the experimental
   declaration and regenerating; record why the benefit did not justify its
   storage or write cost. A rejected or deferred candidate needs no production
   schema change.

The normal declaration and reconciliation path takes over after acceptance.
The advisor itself has no apply mode.

## DuckLake

DuckLake has no secondary indexes, and the advisor does not translate Postgres
candidates into lake recommendations. A lake access-path improvement is a
separately measured partitioning or sort-on-write experiment. Use the
`ducklake-performance` and `ducklake-lakehouse` guidance for that experiment.
