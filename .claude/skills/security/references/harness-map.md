# Harness map: category → exact test → how to extend

The file that keeps "prove it + lock it" honest. For each vulnerability class it names the **real**
existing test file whose pattern you clone, the test *kind*, and the move. This is the load-bearing
reference — if a finding has no row here, add the row before writing the test.

## Contents
- The six test shapes in this repo
- The map (one row per class)
- How to clone each shape
- What can't be a hermetic test (and what to do instead)

## The six test shapes in this repo

| Shape | Run by | Pattern exemplar | Use for |
|---|---|---|---|
| **Static posterity gate** | `cargo test` | `rust/crates/er-schema/tests/freeform_sql.rs`, `declared_names.rs` | structural invariants across the whole workspace |
| **Env-gated pg integration** | `cargo test` w/ `ER_TEST_PG_DSN` | `rust/crates/er-server/tests/pg_auth.rs`, `pg_orgs.rs`, `pg_steward.rs`, `pg_webhooks.rs` | handler behaviour against real Postgres |
| **Plan-vector** | `cargo test -p er-sql-check` | `rust/crates/er-sql-check/src/stage.rs` tests | generator SQL over real config vectors |
| **Co-located unit** | `cargo test` | `#[cfg(test)] mod tests` in `webhook.rs`, `config_check.rs`, `dispatcher.rs` | pure functions (URL guard, escaping, path building) |
| **Playwright functional** | `pnpm test:e2e` | `frontend/tests/functional/{security,auth,impersonation}.spec.ts` | BFF behaviour against the mock stack |
| **Vitest unit (frontend)** | `pnpm test` | `frontend/tests/unit/*.test.ts` (note: `.test.ts`, not `.spec.ts`) | pure TS (limiter, tool allowlist) |

## The map

| # | Class | Code under test | Test home | Shape |
|---|---|---|---|---|
| 1 | Lake-location uniqueness across datasets — the `(catalog, catalog schema, data path)` triple, not the catalog alone | `er-server/src/read.rs` `open_org_lake`, `src/schema.rs` `open_lake_env` | **NEW** `er-server/tests/pg_tenant_isolation.rs` (clone `pg_orgs.rs`). Not covered by `pg_lake_catalog_schema.rs`, which pins DuckLake's re-attach refusal rather than cross-dataset uniqueness | env-gated pg |
| 2 | Cross-org read → 404 | `er-server/src/lib.rs` `guard` | extend `er-server/tests/pg_auth.rs` | env-gated pg |
| 3 | Webhook SSRF → IMDS (**guard built**) | `er-server/src/webhook.rs` `client`/`post`/`emit`; reg in `lib.rs` `create_webhook` | units in `webhook.rs`; `tests/pg_webhooks.rs` (register blocked) + `tests/pg_webhook_deliver.rs` (deliver refused); **`tests/egress_guard.rs`** is the posterity gate — it fails if `er-server/src` names the unguarded entry points, `Egress::Unguarded`, or `reqwest::Client::new()` | unit + env-gated pg + static gate |
| 4 | Config-as-code raw SQL | `er-config/src/lib.rs` `BlockingRule.expr`, `Training.deterministic_rules`, `em_blocking_rules`; `er-server/src/config_check.rs` | extend `config_check.rs` `#[cfg(test)] mod tests` (parse the two `training` lists it ignores today) | unit |
| 5 | CSV formula injection | `er-server/src/read.rs` `merge_plans_csv`/`csv_cell` | co-located unit in `read.rs` | unit |
| 6 | MAX_KEYS `\u{1f}` bypass | `er-server/src/read.rs` `keys_from_query` | co-located unit in `read.rs` | unit |
| 7 | `:action` path-rewriter confusion | `er-server/src/lib.rs` `rewrite_action_path` | co-located unit, or `er-server/tests/http.rs` (no pg needed) | unit |
| 8 | Path traversal via config source names | `er-server/src/dispatcher.rs` (`{drop_root}/{source}.csv`) | unit in `dispatcher.rs` + a reject case in `config_check.rs` | unit |
| 9 | Assertion abuse (forced merge) | `er-server/src/lib.rs` `add_assertion` | extend `er-server/tests/pg_steward.rs` (nonexistent key → 422, not staged) | env-gated pg |
| 10 | Config-publish panic / threshold range | `er-standardize/src/lib.rs` (`spec.columns[...]` index); thresholds in `er-config` | `config_check.rs` unit + a `stage.rs` plan-vector case (missing mapped column → error, not panic) | unit + plan-vector |
| 11 | Request-lane DoS | `er-server/src/lib.rs` `match_preview`, `connect_pg` | **NEW** static gate: handlers use a pooled client; preview work is bounded — *partial coverage, flag it* | static gate |
| 12 | Mass-assignment hardening | `er-config` + `er-server` request/config DTOs | **NEW** static gate: every request/config DTO has `#[serde(deny_unknown_fields)]` | static gate |
| 13 | Unguarded / dangling routes | `er-server/src/lib.rs` `build_routes` | **NEW** static gate: every declared route is reachable + reaches `guard`/`operator_only` | static gate |
| 14 | Prompt injection / PII→LLM | `frontend/src/lib/assistant/tools.ts` | **NEW** `frontend/tests/unit/assistant-tools.test.ts` (closed allowlist, org bound to session) + **NEW** `frontend/tests/functional/assistant.spec.ts` (injected prompt still 404s other org) | vitest + Playwright |
| 15 | Login brute-force | `frontend/src/app/api/auth/login/route.ts` | limiter vitest unit + extend `frontend/tests/functional/auth.spec.ts` (N fails → 429/lockout) | vitest + Playwright |
| 16 | Unvalidated `org` segment | `frontend/src/app/api/admin/orgs/[org]/register/route.ts` | vitest unit on the validator; functional case | vitest + Playwright |
| 17 | Error-message info leak | `er-server/src/lib.rs` `detail_err` callers (`format!("db: {e}")`) | **NEW** static gate: no `format!("...{e}")`-shaped error reaches a response body | static gate |
| 18 | Secrets / IaC | `infra/terraform/.../builder.tf`, `modules/eks/main.tf`, `frontend/dev/`, `.claude/settings.local.json` | **deferred to the CI layer** — documented in `secrets-iac.md`, not a Rust/TS test | (CI, later) |
| 18a | Runner tenant S3 boundary | `er-server/src/executor.rs`, `infra/terraform/modules/tenant-runner`, `tenant-runners.json` | executor identity units + `pg_run_all_dag.rs` submitted manifest; Terraform mock-provider tests; chart enrollment check; `runner-isolation-test.py` rejects false positives. Actual AWS boundary requires main-only `runner-isolation.yml` with own-prefix controls and cross-prefix AccessDenied | unit + env-gated pg + CI + live acceptance |

| 19 | Entity internal fields in public schemas, bindings and responses | column visibility, generated wire types, `er-server/src/openapi.rs`, public list handlers | `er-entity-lint` V19 fixtures; generator units; `openapi.rs` contract/serialization regressions and `the_public_document_exposes_no_internal_surface` (no `/v1/internal/` path, no operator role, no non-public catalog column, derived from the catalog); `er-server/tests/wire_serialization.rs` (no `Json(json!(<ident>))` in handler source); `pg_webhooks.rs` listing; `pg_task_instances.rs` viewer task listing with an active synthetic fallback credential | lint + unit + static gate + env-gated pg |
| 20 | A credential on an exportable span | `er-server/src/lib.rs` `create_key` (holds the plaintext between `pg::issue_key` and the body), the request span in `telemetry.rs` | `er.api_key` / `er.api_key_hash` declared `Pii::Never` in `er-span` (registry + collector-allowlist gates); `er-server/tests/telemetry_secrets.rs` (no tracing call names a credential); `er-server/tests/pg_key_telemetry.rs` (exported spans of a real mint/revoke carry `er.key_id`, no secret value; audit rows carry the trace). The shape gate is the one that catches `record` on an undeclared field, which is a silent no-op the runtime test cannot see | static gate + env-gated pg |
| 21 | Super admin by the staff domain (#1401) — granted on `hd` AND the email's domain AND `email_verified`, never the address; re-checked on every Google sign-in; ridden only on a 12h absolute session | `frontend/src/lib/auth/staff.ts` (`isStaffAccount`, `createStaffUser`, `recheckStaff`); `session.ts` (`absoluteExpiry`, and the guard in `identityFromToken` that withholds a domain grant from any other session) | `frontend/tests/unit/staff-rule.test.ts` (the look-alike table, revoke, a manual grant never demoted, a password account never promoted, the fake-clock 12h with a sliding control) + `frontend/tests/functional/staff-signin.spec.ts` (mock IdP: grant, look-alikes, revocation → 404 and the old session ended, impersonation, the audit pair) | vitest + Playwright |
| 22 | Confused deputy through an S3 connection (#1767): this system assumes a customer's role with an external id, which stops one tenant borrowing another's role only while this system chooses it | `er-server/src/connections.rs` `s3_settings` (a request never sets `external_id`), `assume_refusal` and the chokepoint `s3_client` (only an id of the generator's shape); `pg.rs` `assume_refusal` (no other connection, any org, active or retired, holds it), called by the test handler, the ingress poll and delivery planning | co-located units in `connections.rs` (`a_caller_supplied_external_id_is_refused_on_create_and_on_patch`, `only_an_external_id_this_system_generated_is_assumed_with`) + the confused-deputy phase of `tests/pg_connections_generic.rs` (a copy of another org's id and a short chosen id, seeded the way the pre-#1767 API stored them, are refused before STS). Both were seen failing on the pre-fix code | unit + env-gated pg |
| 23 | Free records minted by a flag (#1787): a dataset flagged `sample` keeps up to `SAMPLE_RECORDS` (the bundled sample's 198) of its records out of the allowance, org-wide, so whoever may set the flag may mint free records | `er-server/src/lib.rs` `create_dataset` (`sample: true` only with the operator token, on both the provisioned and the BYO path; nothing sets it later), `DatasetPatch` (`deny_unknown_fields`, so `{"sample": true}` is a 422 and never a silent no-op), `counted_records` / `counted_increase` (the cap); the BFF's `POST /api/orgs/[org]/datasets` spends the operator token on it only for `meridian-sample` while the tours are on | phase 1 of `tests/pg_sample_dataset.rs` (an admin key cannot create a sample dataset or flip one; seen failing against the flag without its gate, collecting every path that let it through) + its phase 2 (the cap, from deliveries in flight) + co-located units in `lib.rs` (`a_sample_is_free_up_to_the_bundled_samples_size_and_no_further`, `the_exemption_is_the_bundled_samples_size`) | env-gated pg + unit |
| 24 | Cross-account power on the wrong identity (#1848, #1858): only the connector role may assume a customer's role, and only tag-free. A tenant runner evaluates tenant SQL and must hold no STS grant at all | `infra/terraform/modules/connector-identity` (the one `assume-customer-roles` statement, `disable_session_tags = true`, read-only delivery staging), `modules/tenant-runner` (no customer-role input), `envs/{dev,prod}/pod_identity.tf` | `modules/connector-identity/tests/connector.tftest.hcl` (tag-free association seen failing under `disable_session_tags = false`; one AssumeRole statement with both conditions; GetObject on `*/exports/delivery-*` only) + `modules/tenant-runner/tests/isolation.tftest.hcl` `no_cross_account_grant` (no `sts:` action in any tenant role policy, wired as the envs wire it; seen failing while the module still took the envs' customer-role statement) | Terraform mock-provider tests, run by `tf-validate-all.sh` in infra CI |

## How to clone each shape

**Static posterity gate** (clone `freeform_sql.rs`). A plain `#[test]` that walks the workspace
(`walkdir` over `rust/crates/*/src`), collects offenders into a `Vec<String>`, and asserts it is
empty with a message that *names each offender and the remedy*. Always include a sanity assert
(`assert!(files_scanned > N, "scan found too few files — the walk is broken")`) so a broken walk can't
pass vacuously. The message is the UX — copy the "here is what to do" tone of `freeform_sql.rs`.

**Env-gated pg integration** (clone `pg_auth.rs` / `pg_orgs.rs`). **Exactly one `#[tokio::test]`
per file**, with sequential phases inside it — enforced by `er-server/tests/pg_serial.rs`, because
the tests in a binary run concurrently and every Postgres test in the crate shares one schema it
drops and recreates on entry. A second test function in the file races the first. That failure mode
is especially nasty here: it passes locally and in the CI `test` job (both skip without a DSN) and
only fails in the DuckLake e2e job. First line:
`let Ok(dsn) = std::env::var("ER_TEST_PG_DSN") else { eprintln!("skipping: ER_TEST_PG_DSN unset"); return; };`
Build `app(AppState::with_pg(&dsn).await?)`, drive requests with `oneshot(req(...))`, assert
status + body. Seed orgs/keys via the same helpers the neighbouring tests use. These run under
`make check-e2e` and the CI `ducklake-e2e` job; they self-skip locally without the DSN.

**Plan-vector** (clone `stage.rs` tests). Feed the generator a real `er_config` fixture (`TEST_CONFIG`
there), plan every shape via DataFusion, assert it plans (or, for the panic case, that a malformed
config returns `Err`, not a panic). Add new vectors beside the existing person/account ones.

**Co-located unit** (clone the `#[cfg(test)] mod tests` already in `webhook.rs`/`config_check.rs`).
Pure function in, assertion out. For the URL guard: a table of `(url, expected_allowed)` covering
`https` public (allow), `http` (deny), loopback, `10./172.16/192.168`, `169.254.x` link-local,
`[::1]`, and a DNS name that resolves to a private IP (resolve-then-check, to catch rebind).

**Playwright functional** (clone `security.spec.ts`). It already asserts no `erk_`/`mock-operator-token`
appears in any response — extend that file or add a sibling using the same page/fixture setup.

**Vitest unit** (clone an existing `frontend/tests/unit/*.test.ts`, e.g. `crypto.test.ts`). `.test.ts`
suffix, picked up by `pnpm check`/`pnpm test`.

## What can't be a hermetic test (and what to do instead)

- **k8s-egress SSRF to IMDS** — not locally reproducible. The app-layer URL guard unit test IS the
  lockable PoC; the egress NetworkPolicy is defence-in-depth whose proof is the manual
  `.claude/skills/infra-platform/references/infrastructure.md` §17 behavioral probe. State this in the finding; don't claim the unit test
  covers the network leg. See `ssrf-egress.md`, beside this one and reached from the skill body.
- **Webhook *delivery*, brute-force, request-lane DoS, `match-preview`** — need a running stack.
  Express the PoC AS an env-gated integration / Playwright test on the existing tiers
  (`ER_TEST_PG_DSN`, `DEDUPE_E2E_DUCKLAKE`, `FRONTEND_E2E`) against `frontend/dev/compose.yaml`. PoC
  and regression test are then the same artifact. `/pentest live` runs these; hermetic mode skips them
  and says so.
- **Request-lane DoS** has no crisp functional assertion — settle for the structural gate (#11) and
  mark it *partial coverage* in the report.
