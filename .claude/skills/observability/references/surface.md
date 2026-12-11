# The instrumentation surface

Derived from the workspace. Prose outside the GENERATED markers survives
regeneration; do not hand-edit inside them.

For the declared **metrics** and the dimensions a metric may never carry, read
`references/telemetry-reference.md` instead — it is generated from
`er-obs/src/registry.rs` by that crate's own test and byte-compared, so it
cannot drift from what is emitted. It is reached from the skill body.

## Contents

- [Which side of the split each crate is on](#which-side-of-the-split-each-crate-is-on) —
  who emits, who collects
- [Roles](#roles) — what each entry point reports as
- [The gates](#the-gates) — what enforces the rules, and where
- [Structured events versus bare stderr](#structured-events-versus-bare-stderr) —
  the derived adoption gap

<!-- BEGIN GENERATED: obs-surface -->
### Which side of the split each crate is on

**Depend on `er-span` — they use the emission helpers.** Only the
entry-point crates listed below may also depend on `er-obs`:

- `dedupe-core`
- `er-entities`
- `er-server`

**Depend on `er-obs` — they own an entry point and install the
subscriber.** Note this is not the same as "binary crates": some of
these have a `lib.rs` too, which is why both crates' module docs
describing the line as bin-versus-lib are imprecise:

- `dedupe-cli`
- `er-cli`
- `er-entity-cli`
- `er-mcp`
- `er-server`

### Roles

What each entry point passes to `er_obs::init`, the `service.name` and
`er.role` it therefore reports as, and whether the Helm charts ship it
as a workload. The last column is why "unattended" is not "deployed":
a local tool can still be unattended.

| `Role` | `service.name` | Ships as a workload |
|---|---|---|
| `Api` | `er-api` | yes |
| `Dispatcher` | `er-dispatcher` | yes |
| `Task` | `er-task` | yes |
| `Cli` | `er-cli` | **no** — local tool |
| `EntityCli` | `er-entity` | **no** — local tool |
| `Dedupe` | `dedupe` | **no** — local tool |
| `Mcp` | `er-mcp` | **no** — local tool |

### The gates

Every test enforcing a rule in the skill body, with the first line of
its own module doc. Each is a **module of its crate's single test
binary**, not a target of its own, so run one with
`cargo test -p <crate> --test main <module>`:

- `er-obs/tests/adopts_parent_context.rs` — A job span inherits the trace id of the request that enqueued it.
- `er-obs/tests/cardinality.rs` — No metric may carry a dimension that costs money without anyone choosing to.
- `er-obs/tests/no_pii_in_exported_spans.rs` — A record value must not reach an exported span, asserted on the bytes.
- `er-obs/tests/otlp_export.rs` — A span, over a real socket, in both of this workspace's runtime shapes.
- `er-obs/tests/reference.rs` — The observability skill's `references/telemetry-reference.md` is generated from the registry, byte for byte.
- `er-schema/tests/collector_allowlist.rs` — The collector's attribute allowlist still covers what the code emits.
- `er-schema/tests/span_boundaries.rs` — The posterity gate for blocking hops: no bare `spawn_blocking` in the control plane.
- `er-schema/tests/sql_span_pii.rs` — The PII boundary on spans, enforced rather than documented.
- `er-schema/tests/telemetry_layering.rs` — The telemetry layering rule: only a crate that owns an entry point may depend on `er-obs`.

### Structured events versus bare stderr

A `tracing` event carries its span ancestry, so it is attributable to a
run, a job and a tenant; an `eprintln!` is a line on stderr and nothing
more. Fluent Bit ships both, so neither is lost — but only the first can
be grouped, filtered by target, or joined to a trace.

**Product files emitting structured events:**

- `er-cli/src/lib.rs`
- `er-duckfleet/src/execution.rs`
- `er-mcp/src/main.rs`
- `er-obs/src/identity.rs`
- `er-obs/src/init.rs`
- `er-obs/src/otlp.rs`
- `er-obs/src/propagate.rs`
- `er-server/src/ai_review.rs`
- `er-server/src/bedrock.rs`
- `er-server/src/browser_api/assistant.rs`
- `er-server/src/browser_api/config_versions.rs`
- `er-server/src/browser_api/public_counts.rs`
- `er-server/src/browser_api/segment_export.rs`
- `er-server/src/contact.rs`
- `er-server/src/cost_roll.rs`
- `er-server/src/dags/control/ai_review.rs`
- `er-server/src/dags/control/delivery.rs`
- `er-server/src/dags/control/mod.rs`
- `er-server/src/dags/tasks.rs`
- `er-server/src/dictionary_edit.rs`
- `er-server/src/dispatcher.rs`
- `er-server/src/dispatcher_bin.rs`
- `er-server/src/duckfleet_tasks.rs`
- `er-server/src/exec_task.rs`
- `er-server/src/executor.rs`
- `er-server/src/exports.rs`
- `er-server/src/fixups.rs`
- `er-server/src/lib.rs`
- `er-server/src/mail.rs`
- `er-server/src/main.rs`
- `er-server/src/manual_merge_selection.rs`
- `er-server/src/merge_apply.rs`
- `er-server/src/ops.rs`
- `er-server/src/pg.rs`
- `er-server/src/remote_attempts.rs`
- `er-server/src/result_delivery.rs`
- `er-server/src/satoken.rs`
- `er-server/src/shutdown.rs`
- `er-server/src/source_activation.rs`
- `er-server/src/source_activation/command.rs`
- `er-server/src/source_activation/sample.rs`
- `er-server/src/source_analysis.rs`
- `er-server/src/survivorship_suggest.rs`
- `er-server/src/telemetry.rs`
- `er-server/src/web_impersonation.rs`
- `er-server/src/web_members.rs`
- `er-server/src/web_mutation_audit.rs`
- `er-server/src/web_session.rs`
- `er-server/src/web_signup.rs`
- `er-span/src/lib.rs`

The set below is split by `er_obs::init::Role::is_unattended`, because
whether a bare `eprintln!` is a defect depends entirely on whether
anyone is reading that stderr as the output of a command they typed.
Unattended roles are
`Api Dispatcher Mcp Task`;
attended ones are
`Cli Dedupe EntityCli`.

Note `Mcp` is unattended without being **deployed** — `er-mcp` is in
no Dockerfile and no chart — which is why the predicate is not called
`is_deployed`.

#### The actual gap — an unattended process writing unstructured stderr

Nobody reads these terminals. Each line here is consumed later by a log
shipper or a host process, with no span ancestry to attribute it and no
target to filter it by. **These are worth converting:**

- `er-server/src/api_check.rs` — `Role::Api/Cli/Dispatcher/Task`

#### Correct as-is — attended output

Here stderr **is the product**: `er-entity check`'s output is asserted
by tests, `er-entity lint` prints diagnostics a human acts on, and
`dedupe`'s "wrote N rows" is read by whoever typed the command.
Routing these through the subscriber would wrap them in JSON and put
them behind `RUST_LOG`. **Do not convert them:**

- `dedupe-cli/src/main.rs` — `Role::Dedupe`
- `er-cli/src/cli.rs` — `Role::Cli`
- `er-cli/src/profile.rs` — `Role::Cli`
- `er-entity-cli/src/main.rs` — `Role::EntityCli`

#### Cannot emit — no subscriber installed

These binaries never call `er_obs::init`, so a `tracing` event
would go nowhere. `eprintln!` is the only channel they have:

- `er-server/src/bin/er-openapi-check.rs` — installs no subscriber

**Mid-conversion — both idioms in one file.** Expected and not a
defect: an unattended role's operational diagnostics become events while
its genuine user-facing output stays an `eprintln!`.

- `er-cli/src/lib.rs`
- `er-obs/src/init.rs`
- `er-server/src/mail.rs`
- `er-server/src/main.rs`
<!-- END GENERATED: obs-surface -->
