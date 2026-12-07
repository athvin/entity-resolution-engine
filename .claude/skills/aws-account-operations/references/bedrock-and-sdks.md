# The AWS SDK surface, and Bedrock's two halves

## Contents

- One crate has AWS dependencies, and its feature pins are load-bearing
- `aws sso login` does not work for a locally-run `er-server`
- Bedrock: two halves, in two stacks
- Bedrock is the AI provider, behind a switch
- Two S3 paths, with two different identities
- The one long-lived access key

## One crate has AWS dependencies, and its feature pins are load-bearing

`er-server` is the **only** crate in the workspace with AWS dependencies. Which
crates those are is the generated table in `footprint.md`, reached from the skill
body — read it there rather than from a list here, because this section carried a
hand-copied three-crate `toml` block that was still describing `aws-sdk-s3` as a
future addition after it had been added.

What matters is the *shape* every one of them must keep:

```toml
{ version = "…", default-features = false, features = ["rt-tokio", "behavior-version-latest"] }
```

`default-features = false` is **not** tidiness, and relaxing it breaks the build
rather than merely adding weight. Two independent reasons, both recorded in
`Cargo.toml` beside the deps:

1. The default feature set pulls `aws-lc-rs`, whose `-sys` crate needs `cmake`
   that the `rust:1-bookworm` build image does not have. `rustls-ring` is the
   deliberate substitute — see the rust-conventions skill for the workspace TLS
   policy this is part of.
2. The defaults add credential providers the server cannot use anyway. It
   authenticates by **EKS Pod Identity**, which is the container-credentials
   provider already in the base chain.

Adding any further AWS crate means repeating that same shape. Use `cargo add`
with `--no-default-features` rather than hand-editing, per the repo convention.

## `aws sso login` does not work for a locally-run `er-server`

This follows directly from reason 2 above: the `sso` and `credentials-process`
providers are excluded, so a developer who has run `aws sso login` still has an
`er-server` that cannot authenticate to SES.

That is intended. Dev wants `ER_MAIL_BACKEND=log`, which is what the absent
credential degrades to. A locally-run server failing to send real email is the
correct behaviour, not a setup problem to debug.

(The excluded providers also require a Rust newer than the floor was at the
time, which was a second reason to leave them out — moot now that
`time`'s RUSTSEC-2026-0009 fix raised the workspace floor anyway. The MSRV
itself belongs to the rust-conventions skill; it is not restated here.)

## Bedrock: two halves, in two stacks

A model is callable only when both halves hold, and they live in different
stacks because they have different scopes (#1814):

| Half | What it is | Where |
|---|---|---|
| **Model access** | the account accepting Anthropic's terms: one agreement per model (a usage-priced offer) and the first-time-use form | `envs/core/bedrock.tf`. It is account-wide, so it serves dev and prod alike |
| **Permission** | the invoke policy on each identity that calls a model, delivered by its Pod Identity association | `envs/dev/bedrock.tf`, `envs/prod/bedrock.tf` |

Without an agreement, `InvokeModel` answers `AccessDenied` / `Operation not
allowed` however the IAM reads; the product reports either as a refusal of
access an operator must fix, and never retries it (#1812). **The agreement list
is the set of models the code calls by default.** On Bedrock that is only the
deployment's profile (`ER_AI_BEDROCK_MODEL`, and the web's two `ERWEB_*_MODEL`
values): an org's chosen model is a first-party id, so it is used only for an
org on its own Anthropic key, never sent to Bedrock. The form is required only
for Anthropic models older than Claude Opus 4.7, and is filed once for the
account. **AWS refuses the submission for this account**
(`ValidationException: Your account is not authorized to perform this action`,
asking for a support case). That is an account-level refusal no IAM grant gets
past, so `bedrock_submit_use_case_form` holds it off until the owner's support
case enables it (#1818). The provider cannot update the form, so its values are
write-once.

**The identities that hold the grant are the ones that call a model:** the
`er-api` pod role (er-server's interactive operations and the BFF container,
which shares the pod), and the runner roles, shared and enrolled. The runners
need it because the unattended `ai_review` calls the model from its `adjudicate`
task pod, which signs as `er-runner`. The dispatcher has no grant, because it
never calls a model. In dev, `er-runner` is bound in `ci` for this reason.

The current Claude models have **no single-region endpoint**, so what gets
invoked is a cross-region *inference profile* (`us.anthropic.claude-*`,
`global.anthropic.claude-*`), and the foundation-model statement has to allow
every region the profile routes to. A policy written against a bare model ARN in
one region will not work. The profile ARN is regional, so the pods must call
from `us-east-2`. The Pod Identity webhook sets `AWS_REGION` to that in every
associated container.

To check the account side, use the read-only calls
`aws bedrock get-foundation-model-availability --model-id <id>`. Look for
`AUTHORIZED` plus an `agreementAvailability` of `AVAILABLE`; `PENDING` is AWS
still setting up the agreement.

## Bedrock is the AI provider, behind a switch

Since #1812 (the owner's decision of 2026-12-06) the AI features run on Claude
on Bedrock, signed by Pod Identity. Two callers, each switched by environment —
with nothing set, both stay on the first-party Anthropic API:

| Caller | Switch | Client |
|---|---|---|
| er-server (er-api, er-dispatcher, the `ai_review` task pod) | `ER_AI_PROVIDER=bedrock`, `ER_AI_BEDROCK_MODEL`, `AWS_REGION` | `aws-sdk-bedrockruntime` `InvokeModel` (`er_server::bedrock`) |
| the web app's assistant (`er-web`) | `ERWEB_AI_PROVIDER=bedrock`, the two `ERWEB_*_MODEL` profile ids | `@anthropic-ai/bedrock-sdk`'s `AnthropicBedrock` |

The mechanics, the error mapping and what Bedrock does not support are the
er-server-control-plane skill's `ai-execution.md`. What matters from the
account's side:

- **Which identity calls** is the grant list above: interactive operations
  as `er-api`, the assistant as `er-api` too (Pod Identity serves both
  containers of the merged web-api pod, read on er-dev `ci` on 2026-12-06),
  and the unattended `ai_review` from its task pod as `er-runner` or the org's
  tenant runner. A role missing the grant shows as a refusal of access on
  exactly the path it serves.
- **A failing AI feature is now possibly a Bedrock problem**, in two shapes:
  `AccessDeniedException` (the calling role lacks `bedrock:InvokeModel` on the
  profile or the foundation model) or `Operation not allowed` (the account has
  no model access yet). er-server logs Bedrock's own message at `warn`
  ("Amazon Bedrock refused the call") with the code; a response says only that
  access was refused.
- **An org's own Anthropic key never goes to Bedrock.** A failure on an
  own-key org is an Anthropic-key problem, not an IAM one.

## Two S3 paths, with two different identities

Getting these the wrong way round sends a debugging session to the wrong layer,
so they are worth separating explicitly:

| Path | Reached by | Identity |
|---|---|---|
| **lake** reads and writes | nothing — DuckDB has no S3 path here | none; a lake is a filesystem path |
| **dropped-object ingestion** — the poller that downloads a delivered object into the tenant's `drop_root` | `aws-sdk-s3` | EKS Pod Identity |

**Only the second row runs.** The lake row used to read "the static `ER_S3_*`
key"; that key was retired because nothing consumed it — the Rust engine has no
`httpfs`/`aws` load, no `CREATE SECRET` and no `ER_S3_*` reader, so an `s3://`
lake cannot be opened from Rust at all and the data path in-cluster is EFS at
`/srv/er`. The ATTACH options and that gap's status belong to the
ducklake-lakehouse skill.

The operational consequence is now the simple one: **every S3 identity in this
account is Pod Identity**, with no static-key exception to reason around and
nothing lake-shaped that fails to expire. So an S3 failure *is* an association
question — if it is reaching S3 at all, it is the ingestion poller.

The ingestion path keeps the engine reading the local filesystem, which is why
`delivery_preconditions` / `finish_delivery` stay the single landing path rather
than the engine gaining a second way in.

## The one long-lived access key

No IAM users exist for humans, and **no service identity holds a long-lived key
any more.** This section has counted down from two to zero, which is worth
keeping because each one went for a different reason:

- **SES** was going to need its own key, because its SMTP interface does not
  accept credentials derived from temporary ones. The Rust mailer calls the SES
  **API** instead and signs with Pod Identity, so that key was never created.
- **The S3 lake key** was deleted outright. Not migrated — it had no consumer,
  as the section above explains, and the grants it carried already sat on the
  `er-dev-runner-pod` Pod Identity role.

What remains is **one** key, and it is not a service identity: the `er-builder`
profile is backed by a never-expiring `AdministratorAccess` static key created
for the build loop. Read its posture from `builder.tf` rather than from memory —
it is **kept indefinitely by owner decision**, not scheduled for deletion, and
the earlier claim here of "a scheduled deletion before the production gate" was
wrong. It coexists with prod because explicit `DenyProd*` statements override
its Allow, so it cannot mutate `er-prod-*`; the deliberate hole is that
`iam:CreateAccessKey` is not denied. It is still the one identity none of the
three guardrail layers constrains. See `mcp-and-guardrails.md`.
