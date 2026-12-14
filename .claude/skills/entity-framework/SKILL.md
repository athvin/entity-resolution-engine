---
name: entity-framework
description: Explains this repo's entity framework — the YAML-driven schema and SQL governance where every table is an entity.yaml, every persistent SQL statement is a declared .sql+.yaml file (or a plan-vector-tested generator), and er-entity-gen emits the Rust structs, DuckLake/Postgres DDL, Arrow schemas, TypeScript bindings and typed query functions. Use when adding or changing a table, column, or SQL statement; when adding a lake read or write; when `er-entity verify`, an E0xx diagnostic, the oracle, or a posterity gate (declared_names, freeform_sql, lake e2e, pg coverage) fails; or when asked how entities/ or the generated er-entities crate works. For local gates see rust-conventions; for CI wiring see ci-and-supply-chain.
---

# The entity framework

One YAML per table drives everything: the Rust struct, both stores' DDL, the
Arrow schema, the TypeScript binding/reader, and the typed query functions.
A generator (`er-entity-gen`) and a DataFusion-based analyser (`er-sql-check`)
share one catalog, so what the code compiles against, what the database holds,
and what each statement returns can never drift apart.

**The one rule:** no schema and no persistent SQL is hand-written outside the
declared authorities. Every persistent statement is one of three governed kinds:

1. **A declared statement** — `entities/<entity>/<op>/<name>.{sql,yaml}`,
   planned by the analyser, emitted as a typed Rust function
   (`er_entities::<entity>::<op>::<name>`).
2. **A plan-vector-tested generator** — config/tenant-driven SQL (golden marts,
   survivorship/master election, merge plans, standardize stages) whose real
   output is planned in CI over representative config vectors
   (`rust/crates/er-sql-check/src/stage.rs` tests).
3. **The engine core's model plane** — dedupe-core's model-derived
   blocking/scoring/clustering SQL, governed by captured golden fixtures
   (an execution oracle), never by the static analyser.

The three visible exemptions: session-temp scratch reads
(`Session::query_scratch_strings`), `dedupe-cli`'s operator-named outputs, and
catalog introspection (`Session::lake_table_exists` / `relation_row_count`).
Everything else is gated — see [references/gates.md](references/gates.md).

## File map

| What | Where |
|---|---|
| Entity definition | `entities/<name>/entity.yaml` (the inventory is generated — [references/entities-index.md](references/entities-index.md)) |
| Declared statements | `entities/<name>/{create,read,update,delete}/<stmt>.{sql,yaml}` |
| Generated Rust (structs + query fns + `batch.rs` + `schema.rs` + `catalog.rs`) | `rust/crates/er-entities/src/` |
| Generated DDL | `rust/crates/er-entities/ddl/{lake,postgres}/` |
| Generated TypeScript | `frontend/src/lib/entities/{bindings,readers}/` |
| Generated statement manifest | `rust/crates/er-entities/statement_manifest.json` |
| Generated ERD (never hand-edit) | [references/erd.md](references/erd.md) |
| Engine-internal lake relations (non-entity) | `rust/crates/er-schema/src/model.rs` (the S5 registry) |
| The analyser + emitter + E0xx rules | `rust/crates/er-sql-check/` |
| The generator + emitters | `rust/crates/er-entity-gen/` |
| The CLI (`er-entity gen/check/verify/catalog-diff/diff/migrate/erd/index-advice`) | `rust/crates/er-entity-cli/` |
| The reconciler (differ + planner + ledger, both stores) | `rust/crates/er-entity-diff/` |
| Index candidate review and benchmark workflow | [references/index-advice.md](references/index-advice.md) |
| Full design rationale | [references/entity-framework-design.md](references/entity-framework-design.md) |

Everything under the generated directories is owned by `er-entity gen` —
hand-edits are overwritten, and files gen did not emit fail `check` as orphans.
Generation preserves the mtimes of byte-identical outputs and writes only real
changes. Formatter failures are fatal and name the affected output; both `gen`
and `verify` use the same fallible canonicalization.

## Making a change: definition first

The order is always definition → regenerate → use. Copy this checklist:

```
- [ ] 1. Edit the definition (entity.yaml and/or statement .sql+.yaml)
- [ ] 2. Regenerate:  cd rust && cargo run -q -p er-entity-cli -- gen --root ..
- [ ] 3. Verify:      cargo run -q -p er-entity-cli -- verify --root ..
- [ ] 4. Write/update the Rust and frontend code that uses the generated API
- [ ] 5. Commit the definition AND the regenerated artifacts together
```

`verify` = the entity lint pass (V-rules) + the byte-exact staleness check +
orphan scan + the analyser's E0xx passes, in that order. The lint pass
**short-circuits on an error-severity finding**, because every later pass
assumes a conforming catalog. It is CI's gate — the `entities` job's *entity
framework verify* step, not the `lint` job — and part of `make check`. A change that skips step 2 fails CI with "N generated file(s) are
stale or missing".

`er-entity check` and `er-entity verify` are the **same code path** — both
match arms call one function. Treat them as aliases; `check` is not a narrower
staleness-only command, whatever its own help text suggests.

**Live databases are reconciled, not migrated by file.** There are no
migration files. The catalog is compiled into `er-server`
(`er_entities::catalog::catalog()`), and `er-entity-diff`'s reconciler compares
it with a live store's `information_schema`, applies only what is safe (create
an absent relation, add an in-order nullable column or NOT NULL column with a
default, add a missing default, or recreate a history companion/trigger),
refuses everything else
with `ERR_SCHEMA_BREAKING`, and writes one `applied` row per statement to that
store's own `schema_migrations` ledger keyed by the catalog hash (a `verified`
row marks a new catalog version that found the store current). Postgres secondary
indexes have a separate online phase: live definitions come from `pg_index` and
`pg_get_indexdef`, normalized against the generated `CREATE INDEX` spelling.
Missing or invalid indexes and same-name definition changes converge; fresh tables
use ordinary transactional DDL, existing tables use `CREATE/DROP INDEX
CONCURRENTLY` outside a transaction under the index-build advisory lock. An
undeclared live index is ahead/operator-owned and is never dropped merely because
the current catalog omits it. A hand-written migration may approve an exact
`(relation, name)` removal through `ensure_schema_with_approved_index_removals`;
constraint-backed and cross-relation collisions are refused. Every applied index
statement is ledgered. Where it runs:
`ensure_schema` at boot and the pre-upgrade control-plane hook (`public.*`); the start
of every lake job, provisioning, and the deploy's `er-server migrate-tenants`
sweep. A pre-upgrade `--plan` checks every lake read-only; the post-cutover
apply enqueues one low-priority, idempotent `lake_migrate` job per active
**dataset**, falling back to one org-level job for an org with no datasets yet,
deferring busy datasets, with the outcome cached in
`public.tenant_schema_states`. A "tenant" in these names is an (org, dataset)
lake position, not an org; see Tenancy below. Stage-materialised lake relations are skipped —
each run rebuilds them whole. A column the store carries that the catalog does
not declare is **ahead**: reported and never dropped. It is tolerated only when
old-code INSERTs can satisfy it; NOT NULL without a default is breaking until
an operator drops NOT NULL. From the command line, `er-entity diff` and
`er-entity migrate [--apply]` take `--store postgres --dsn <dsn>` or `--store
duckdb --lake-catalog <metadata> --lake-data-path <path>`; `--apply` is the
same reconciler, ledger included. A breaking lake difference means a rebuild
of that dataset's lake; a breaking control difference means a hand-written migration,
verified by the next boot. Bump an entity's `version` only on a breaking
change (type change, rename, drop); an added nullable column is not one.

**Pull requests also compare base and head catalogs.** `make catalog-diff-check`
runs `scripts/ci/catalog-diff.sh`, which fetches the exact base revision when a
shallow checkout lacks it, archives that revision's `entities/`, and compares
both stores with `er-entity catalog-diff`. Additions the live reconciler can
apply are safe; removals, type/nullability/key changes and in-place constraint
changes are breaking. A breaking entity needs a version bump and an exact
relation `--allow-breaking public.<name>` approval. The self-test proves an
unapproved removal fails, the exact approval passes, and a shallow checkout
fetches its missing base.

**Column removal is a two-release deprecation contract.** Release N keeps the
column in `columns`, adds its name to the entity's `deprecated_columns`, and
removes every statement reference; E017 fails full and partial analysis on any
remaining read or write. Release N+1 may remove the deprecated column from
`columns` and the list without a version bump. The live store retains it as an
ahead column until the contract phase. A direct removal, or deprecating and
removing in one revision, remains breaking. The revision gate applies to both
stores, including stage-owned lake entities rather than only reconciler-owned
relations.

## Common workflows

**Add a column to an existing entity** — add the column to
`entities/<name>/entity.yaml` (columns default `nullable: true`; give every
column a `description`), regenerate, then fix whatever stops compiling: any
`returns: entity` statement must now project the new column too (E003 enforces
same columns, same order). Lake note: additive only; a NOT NULL addition needs
a default, which the reconciler backfills before tightening the column.

**Add a new entity (table)** — create `entities/<name>/entity.yaml` with
`kind/version/name/relation/description/key/generate/columns` (see
[references/entities-and-generation.md](references/entities-and-generation.md)
for every field), regenerate, commit. Control-plane tables boot from the
generated `POSTGRES_BASELINE`; lake tables are created in every tenant lake by
the reconciler at the next job start, provisioning or deploy sweep; never
hand-write DDL. A lake relation that is engine-internal (not an entity) goes in
the `er-schema` registry instead — those are the only two doors. A lake
*entity* must also appear in that
registry (the spec list in `er-schema`'s `model.rs`, read at runtime through
`all_specs()`, with the golden JSON updated), because the declared-names gates
read the registry.

**Add a lake read** — a `.sql` + `.yaml` under `entities/<entity>/read/`.
Two shapes:
- `returns: entity` → the full column set in order; the generated fn returns
  `Vec<RecordBatch>` (the Arrow-wire path).
- `returns:` a typed column list (`{ name, type, nullable }`, nullable defaults
  true) → generates a `<Name>Row` struct + fn returning `Vec<Row>`; JSON
  columns come back as `serde_json::Value`; timestamps serialize in DuckDB's
  text form.

Control-plane aggregate reads can also declare typed return columns. They emit
an async `Vec<NameRow>` query under the same statement governance and span;
use this for bounded operational counts rather than loading every entity row.
Typed projections are read-only; control writes retain `returns: entity` or
`returns: none`.

Every lake read carries `AT (VERSION => $snapshot)` (E006). The writer's own
in-transaction reads instead declare `pin: live` with a mandatory `pin_reason`
— and must then NOT carry the pin. Field-level detail and real examples:
[references/statements.md](references/statements.md).

**Add a lake write** — under `create/` (INSERT, MERGE-that-inserts) or
`update/` (UPDATE, MERGE), always `returns: none`; the generated fn returns the
affected-row count. A MERGE needs `mode: partial` (DataFusion cannot plan
MERGE; partial skips only the planner — parsing and the AST rules still run).
Timestamps and JSON cross as text params with `::timestamp` / `::json` casts
in the SQL.

**Bulk append (variable row count)** — never build multi-row VALUES by hand.
Set `append: true` in the entity's `generate` block; gen emits a typed
`AppendRow` struct + `append_rows(conn, &[AppendRow])` (chunked, bound
parameters). `raw_record` is the model.

**Tenant/config-driven SQL** (shape depends on runtime config or the trained
model) — never a statement. Write a Rust generator fn (see
`er_golden::merge_plans_sql` or `er_standardize::int_std_records_sql`) and add
a plan-vector test in `rust/crates/er-sql-check/src/stage.rs` that plans every
shape the generator can emit (vectors are real `er_config` fixture configs —
see `TEST_CONFIG` there; the generator fn lives beside its domain crate, the
way merge plans live in er-golden and standardize in er-standardize). Model-derived SQL inside dedupe-core stays under
its golden fixtures — do not add analyser coverage there.

## Tenancy: a row belongs to a dataset, not to an org

A **dataset** is an independent resolution domain inside an org — its own
lake, config, models, entity ids and golden records. A new **control-plane**
table whose rows belong to one corpus therefore declares BOTH:

```yaml
natural_key: [dataset_id, …]        # the dataset is part of identity
columns:
  - name: org_id                    # denormalized: keeps a scope-safe
    type: varchar                   # lookup to one query, and is what the
    nullable: false                 # org-level surfaces (audit, webhooks)
    references: { relation: orgs, column: id }
  - name: dataset_id
    type: varchar
    nullable: false
    references: { relation: datasets, column: id }
```

**V17** rejects that shape at error severity. Reads filter on `dataset_id`;
`org_id` is there for scope-safety and for the genuinely org-level surfaces.

On the lake there is no scope column at all — isolation is catalog separation,
so a lake read carries no `org_id` or `dataset_id` predicate. V17 skips every
non-Postgres entity, and V11 (error severity) refuses a `references:` or an
index on a DuckLake entity, so copying the shape above onto a lake table fails
generation outright.

Three things stay org-scoped, and the reasons are worth knowing before you
copy the pattern: `jobs` and `task_instances` keep a NULLABLE `dataset_id`
because org-level kinds (`provision`, the migrate sweep) have no dataset;
`tenant_schema_states` likewise, because provisioning records a lake position
before any dataset exists; and the tag VOCABULARY is org-wide while tag
*application* is not.

**A backfill cannot be a declared statement.** Once `dataset_id` is in a
natural key, E005 rightly refuses an UPDATE that assigns it. A migration is
the exception, and it lives as raw SQL in `er-server/src/fixups.rs` with the
rest of the migration SQL — see `0004_dataset_id_required`, which also shows
the ordering constraint worth remembering: the reconciler treats
nullable → NOT NULL as BREAKING and stops the boot, so a tightening runs in
`Phase::BeforeReconcile` and must do its own add-and-fill first.

**Every fixup must also classify itself.** The registry is a triple, so it
cannot be appended to without choosing a `Kind`: `Safe` for additive or
data-only work, or `Contract { after }` for anything that removes or tightens
— where `after` is the catalog hash of the release that STOPPED READING the
thing. That is what makes "you cannot contract in the same release that
expanded" mechanical instead of a convention, and `contract_allowed` refuses a
post-retire command whose store has history but not that release. Normal boots
and the pre-upgrade hook run only `Safe` entries. After old colours retire,
`deploy-schema-contract.sh` requires ready web/API and dispatcher pods at the
new immutable image digest, then `er-server migrate-contract
--expect-image-digest` rejects any active job or live task on another or unknown
digest before applying contract entries and validating `NOT VALID` constraints.
`0013_drop_org_scoped_unique_keys` is the worked gated contract;
`0004_dataset_id_required` is the expand add/fill and `0015` owns its old
org-unique drops. Getting an older release's hash does not need a build at that
commit, since `Catalog::load_dir` over a `git archive` of its `entities/`
reproduces it.

## The rules that bite

- **E006**: lake reads pin a snapshot, or justify `pin: live`. Never both.
- **E011**: no `SELECT *` anywhere — name every column.
- **E005**: a key column is never assigned; identity is never rewritten.
  `natural_key` columns and `created_at` are immutable too (written at insert).
- **E014/E015**: every mutation SETs `updated_at`, and a MERGE matches on
  exactly the declared `natural_key`. Every entity follows the identity
  conventions: `key: [id]` (varchar UUIDv7/sha256, or bigint+serial for
  DB-minted ledgers), `created_at`/`updated_at` always, FKs named
  `<singular(relation)>_id` referencing `id`.
- **E002 (lake)**: `list<varchar>` params cannot bind (duckdb-rs has no LIST
  binding) — pass one `chr(31)`-joined varchar instead.
- **E009**: reading another entity's relation requires naming it under `reads:`.
- **E016**: every control-plane statement declares org, dataset or justified
  internal scope. Scoped reads and mutations bind those parameters in equality
  predicates; inserts bind the corresponding columns, including INSERT..SELECT.
  Lake statements reject these annotations because catalog separation is their
  isolation boundary.
- **Aggregates**: anything but `count(*)` needs an explicit
  `CAST(.. AS BIGINT)` (DuckDB types `sum(BIGINT)` as HUGEINT and the oracle
  fails it), and its result column must be declared nullable.
- **Optional filters**: need a param declared `nullable: true` — statement
  params default non-null, the opposite of columns.

The full rule table with remedies, and the exact spelling of every idiom above:
[references/statements.md](references/statements.md), which is the canonical
copy of both. Some codes the design doc documents are **not implemented** and
never fire; the analyser in `er-sql-check` is authoritative about which codes
exist, so never claim an unimplemented rule in a review.

Those are the **statement** rules (`E0xx`, in `er-sql-check`). The **entity**
rules (`V0xx`, in `er-entity-lint`) are a separate family and documented
differently: every rule carries its own reasoning, so rather than summarising
them here, ask the tool. Codes are append-only — a retired rule keeps its code,
so the next free code is always one past the highest, never a gap.

```
er-entity lint --explain V4    # why the rule exists, plus worked examples
er-entity lint --list          # the whole registry
```

[`references/entity-lint-rules.md`](references/entity-lint-rules.md) is the same
content, generated from the registry and byte-compared by `verify` so it cannot
drift. Adding a rule: [references/gates.md](references/gates.md).

## When a gate fails

| Failure | Meaning | Fix |
|---|---|---|
| `er-entity lint: [V0xx] …` | an `entity.yaml` breaks a convention | `er-entity lint --explain <code>` |
| `… stale or missing` | definition changed without regen | run gen, commit the diff |
| `… orphaned file(s)` | a deleted entity/statement left output behind | delete the named files |
| `er-entity analyse: [E0xx] …` | a statement breaks a rule | see the rule's remedy in references/statements.md |
| oracle (`oracle_lake_reads_match_their_declared_shape`) | DuckDB's real result type ≠ declaration | fix the declared type, or CAST in SQL |
| `declared_names` / `the_lake_contains_only_declared_relations` | an undeclared `lake.main.<x>` | declare it (entity or registry) first |
| `freeform_sql` | `query_strings` caller or `lake.main.` literal in er-server | make it a statement (or `query_scratch_strings` for session temps) |
| `pg_schema_coverage` | `public.*` holds an undeclared table | the table must come from an entity.yaml |

Details, invocations and env vars: [references/gates.md](references/gates.md).
