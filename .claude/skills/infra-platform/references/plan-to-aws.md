# Plan to AWS — the ordered build plan, with acceptance criteria

*The execution companion to `infrastructure.md` (revision 4). That
document holds every design decision and its rationale; this one holds only **order** and
**definition of done**. Each task cites the section that designed it — if a task and the
design disagree, the design doc wins and this file is stale. Written 2026-10-03; executed
against the single-account topology (rev 4, 2026-10-11).*

Tasks are checkboxes so this file doubles as the tracker. A task is **done** when every
acceptance criterion is observed — not when the Terraform applies. That rule is inherited
from infrastructure.md §17: a green apply proves nothing this plan cares about.

---

## Contents

- [Where we start, where we end](#where-we-start-where-we-end)
- [Decision gates](#decision-gates)
- [Phase 0 — Foundations (start here)](#phase-0--foundations-start-here)
- [Track A — application changes — CLOSED](#track-a--application-changes--closed)
- [Phase 1 — Cluster and substrate (needs: Phase 0, D1, D2)](#phase-1--cluster-and-substrate-needs-phase-0-d1-d2)
- [Phase 2 — Developer environments and the Job launcher (needs: Phase 1, Track A, D3)](#phase-2--developer-environments-and-the-job-launcher-needs-phase-1-track-a-d3)
- [Track S — SSO (registrations after D2; implementation after 2.1)](#track-s--sso-registrations-after-d2-implementation-after-21)
- [Phase 3 — Prod (needs: the prod gate, Phase 2)](#phase-3--prod-needs-the-prod-gate-phase-2)
- [Phase 4 — Hardening and the audit run-up (end state)](#phase-4--hardening-and-the-audit-run-up-end-state)
- [Standing rules while executing](#standing-rules-while-executing)

## Where we start, where we end

**Start:** Task 0.1 — the AWS Organization. Nothing else can exist first, and Phase 0
carries everything that cannot be backfilled (audit trails, cost attribution, tamper
evidence). Two long-lead items start in parallel the same week: the domain purchase (gate
D2) and the SSO provider registrations (Track S), because both sit on other people's review
queues.

**End:** Task 4.4 — both static credentials retired and the restore test recorded. At that
point: a developer runs `make dev-up`, refreshes real prod data into their namespace, and
reaches it over the tailnet; prod serves customers behind WAF with SSO login; no long-lived
access key exists in any account; and the audit trails have been accumulating since the
first week, which is what makes a SOC 2 observation window possible at all.

**The dependency shape** (critical path down the left, parallel tracks right):

```
Phase 0  foundations ──────────────┬─► Track A (app images/changes, after 0.6)
   │  gates: D1 Auto Mode,         └─► Track S (SSO registrations, after D2)
   │         D2 domain
Phase 1  cluster + substrate ──────── Track A merges here (1.8 needs images)
   │
Phase 2  dev env + Job launcher ───── Track S merges here (S2 needs a running app)
   │
   │  gate: first prod traffic
Phase 3  prod
   │
Phase 4  hardening + audit run-up  ◄── end state
```

---

## Decision gates

These are not tasks; they are answers the plan blocks on. Resolve each before the phase
that consumes it.

- [x] **D1 — Auto Mode or self-managed Karpenter** (§5.5, §18.3). **Resolved 2026-10-10:
  Auto Mode.** `do-not-disrupt` is honoured across consolidation policies and NodePools
  expose `consolidationPolicy: WhenEmpty` + `consolidateAfter`; the ~12%-of-on-demand fee
  (charged even on Spot) is ~$10–20/mo at this footprint, with a revisit trigger at
  ~$50/mo recorded in §5.5. Tasks 1.2/1.3 build the Auto Mode branch — no system node
  group, no Karpenter controller to operate; snapshot-prebake (§11.1 rung 3) is off the
  table, so image-pull mitigation stops at SOCI + the image split.
- [x] **D2 — domain** (§18.8). **Resolved 2026-10-10: `dupezero.com`, Cloudflare Registrar.**
  Registrar pins the apex to Cloudflare nameservers, so Cloudflare is the DNS plane —
  external-dns (Cloudflare provider, unproxied records), ACM validation and SES DKIM
  CNAMEs via the Terraform `cloudflare` provider. Track S and 1.4 are unblocked.
- [x] **D3 — progress reporting** (§6.3, §18.5). Decided as **D-PROGRESS**
  (infrastructure-decisions.md): the runner reports its own progress. Amended by
  batch-orchestration-design so it goes through er-server's attempt routes
  (`/v1/internal/attempts/{id}` start / heartbeat / finish) and never holds a DSN.
  Built in `er-server/src/exec_task.rs`; counters land in `task_instances.counters`
  and reach customers through `GET …/jobs/{job_id}/tasks` (#564).
- [ ] **Prod gate** — Phase 3 starts when there is a first paying/piloting tenant, not
  before (§15). Deferral is the design, not slippage.

---

## Phase 0 — Foundations (start here)

*(Rev 4, 2026-10-10: executed against the single-account topology — infrastructure.md
§3 records the collapse and its trade. Checkboxes below reflect actual state.)*

Everything in this phase is verifiable with no cluster running (§15). The ordering rule
inside the phase: **0.6 (cost tags) before any billable resource exists**, because
activation takes up to 24h and never backfills (§16.1).

- [x] **0.1 The account baseline** (§3) — account `er` 797781631727 under Organization
  `o-bqzb54i69b` (kept for Identity Center; otherwise inert).
  - [x] Root MFA on; zero root access keys (`AccountAccessKeysPresent: 0`).
  - [x] Account-level S3 Block Public Access on (§5.6).
  - The former `nonprod` member account (660360495170) is parked empty at the org root.

- [x] **0.2 Terraform bootstrap — two stacks** (§14)
  - [x] State bucket: versioned, SSE-KMS under its own CMK, `use_lockfile` locking.
  - [x] Both bootstrap stacks' state migrated into the bucket; plans clean.

- [x] **0.3 Identity Center** (§8.1)
  - [x] PlatformAdmin 8h / ProdDataReadOnly 4h / ProdAdmin 1h permission sets; access by
    group membership (`developers`, `prod-admins`); zero IAM users for humans.

- [x] **0.4 The two guard denies** (§8.2 — rev 4: inline on the permission sets, no SCP)
  - [x] `DenyProdDataMutation` + `DenyProdIamEscalation` ride `PlatformAdmin`.
  - [x] §17 Phase 0 probe run (2026-10-10): under `PlatformAdmin`, PutObject on an
    `er-prod-*` bucket and `iam:CreateRole er-prod-app-probe` both fail with
    "an explicit deny in an identity-based policy"; under `ProdAdmin` both succeed.
    **Re-run after any permission-set change** — the guard now lives in that layer.

- [x] **0.5 Audit trail, Object Lock, Config** (§8.6, §15)
  - [x] CloudTrail `er-org-trail` logging, multi-region, log-file validation on,
    delivering to the compliance-mode Object-Locked bucket (400d) under its own CMK.
  - [x] validate-logs (2026-10-10): 2/2 digest files valid, 12/12 log files valid.
  - [x] The control test (2026-10-10): under `PlatformAdmin`, deleting an archive object fails with AccessDenied.
  - [x] AWS Config recording, narrow scope.

- [x] **0.6 Cost attribution — before anything billable** (§16.1)
  - [x] CUR 2.0 export (hourly, Parquet, per-resource, Split Cost Allocation Data) delivering to S3.
  - [ ] `Project`, `Environment`, `ManagedBy`, `Developer` activated once they surface in
    billing (~24h after first tagged resource).
  - [ ] Deferred check: first CUR file contains split-allocation columns.

- [x] **0.7 GitHub OIDC + ECR** (§11, §17 Phase 1)
  - [x] `er-pipeline`/`er-api`/`er-web` repositories: tag immutability, scan-on-push,
    last-30 lifecycle. Single registry — replication dissolved with the accounts.
  - [x] OIDC provider + `er-ci-ecr-push` with `sub` pinned to `main`; CI `push-image` job.
  - [x] Probe (2026-10-10): first main push landed via OIDC (after pinning the trust
    policy to GitHub's immutable subject claims); all three images push per commit.
  - [x] Immutability probe: put-image with a different manifest on an existing tag →
    ImageTagAlreadyExistsException. The PR-branch assume-fails negative rides the
    next real PR run (structural via the sub pin).

- [x] **0.8 Branch protection + budget alarms** (§8.6, §16)
  - [x] Direct push to `main` rejected; PR without review cannot merge (1 review + all 36
    checks required; `enforce_admins` off as the conscious solo-operator bypass).
  - [x] Budget alarms at $300 and $600 (ACTUAL + FORECASTED, email).
  - [ ] Fire a test notification and see it arrive.

**Phase 0 exit:** all §17 Phase 0 probes pass, and the two "cannot backfill" systems
(trails, cost attribution) have each produced their first real artifact.

---

## Track A — application changes — CLOSED

**This track is finished, and three of its five items were never going to be done
as written.** Track A was specified against the FastAPI/dbt application; that
application has since been rewritten in Rust and removed, which retired the items
rather than completing them. It is kept here, struck through, because a reader who
finds five unchecked boxes concludes there is 5 items of work outstanding, and
there is none.

All from §14.1. These merged into Phase 1 at 1.8.

- [x] **A.1 Two new images** — **done, at different paths than planned.** The slim API
      image is `rust/Dockerfile` (not `docker/Dockerfile.api`) and the web image is
      `frontend/Dockerfile`. Both acceptance criteria hold: `images.yml` builds and
      pushes both `er-api` and `er-web`, and both run as non-root (`USER 1001` and
      `USER node` respectively). The image carries no dbt or MinIO layer because
      neither exists any more.
- [x] ~~**A.2 `ERSERVER_TENANT_DB_PREFIX`** (§7.2)~~ — **retired, not done.** The
      `ERSERVER_*` namespace belonged to the Python server. The Rust control plane
      hardcodes the tenant database name as `er_t_{safe}` in `provision.rs`. If a
      configurable prefix is still wanted it needs re-specifying against the Rust
      server and a new item; nothing is pending under this one.
- [x] ~~**A.3 Lake prefix normalization** (§7.3)~~ — **retired.** It asked for one
      layout across "CI compose, dev stack, and settings default"; there is no
      `compose.yaml` and no settings module. Lake layout is now four explicit
      variables — `ER_LAKE_CATALOG`, `ER_LAKE_CATALOG_SCHEMA`, `ER_LAKE_DATA_PATH`,
      `ER_LAKE_METADATA_SCHEMA` — which is the normalization this asked for, reached
      by a different route.
- [x] ~~**A.4 FastAPI docs off outside dev** (§4.1)~~ — **moot.** There is no FastAPI
      app. `/docs`, `/redoc` and `/openapi.json` are not served by anything. The
      OpenAPI document is now a build artifact emitted by `er-openapi` and pinned by
      a snapshot test, not a live endpoint to switch off.
- [x] ~~**A.5 Non-root `USER` in `docker/Dockerfile`**~~ — **moot.**
      `docker/Dockerfile` does not exist, and neither does the compose `pipeline`
      service whose pytest command was the acceptance test. Non-root is covered by
      A.1 for both images that do exist.

**Track A exit:** satisfied. The integration-tier run it named (`make check-e2e`
plus a 2h08m single-session pass) described the Python test suite; the equivalent
gate today is `make check` plus `make check-e2e`, and the frontend tiers in
[frontend-testing.md](../../frontend-testing/references/frontend-testing.md).

---

## Phase 1 — Cluster and substrate (needs: Phase 0, D1, D2)

- [ ] **1.1 Network** (§4) — *applied 2026-10-10: er-dev VPC /16, 3 AZs, single NAT, S3 gateway endpoint on both route tables; API inventory confirms zero interface endpoints. The private-instance egress probe remains.*
  - From a private-subnet test instance: S3 reachable with the NAT route removed (gateway endpoint carries it); general egress via NAT; **zero interface endpoints exist**.
- [x] **1.2 EKS cluster** (§5; Auto Mode per D1) — *er-dev ACTIVE 2026-10-10, v1.36 pinned in Terraform, API access entries (PlatformAdmin cluster-admin). Auto Mode supplies compute/storage/LB/CNI controllers, so the addon list reduces to EFS CSI + the Helm-installed pair (external-dns, ESO) in 1.4/1.6.*
  - [x] `kubectl` works via Identity Center.
  - [ ] The `view`-only group cannot read Secrets — deferred until the view mapping exists (prod era).
- [x] **1.3 Nodes + hardening** (§5, §5.1, §5.6; Auto Mode per D1) — *app/runner-sm/runner-l NodePools applied with the §5.1 disruption settings; a probe pod provisioned a node in ~90s.* **The ~90 s is stale (2026-10-24):** measured on a `c6id` probe node, NodeClaim created to Ready is now ~14 s and the whole submit-to-container-running path is ~30 s — see measurements/runner-startup-20261024.json and §18.16. Auto Mode's June 2026 boot improvements are the likely cause. The original figure was a hand observation with no artifact, which is exactly why it went unchallenged for two weeks.
  - [x] `app` NodePool provisions; system pods scheduled.
  - [x] IMDS probe (2026-10-10), refined: a tokenless GET returns 401 (IMDSv1 disabled) and the IMDSv2 token PUT **times out** (hop limit 1) — the credential path is dead, which is the property the probe exists for.
  - [x] A privileged test pod is rejected in a namespace labeled `baseline` (PSS enforcing).
- [ ] **1.4 Edge** (§4.1)
  - A test Ingress gets a Cloudflare DNS record (external-dns, unproxied) and the wildcard cert; reachable over the tailnet; **connection fails from a non-tailnet network** — test both directions.
  - One ALB serves multiple test Ingresses via `group.name`.
- [x] **1.5 EFS** (§7.4) — *er-dev-config: elastic throughput, own CMK, mount targets across the three private subnets, EFS CSI addon via Pod Identity.*
  - [x] Probe (2026-10-10): write on one pod, read on another, through an access point.
  - [x] AWS Backup default plan is attached (policy ENABLED); completed encrypted recovery points verified in dev and prod on 2026-11-09, with 35-day retention. Evidence and repeatable reads: `infrastructure.md` §7.4 (#551).
- [x] **1.6 Secrets** (§9, §9.1) — *ESO 2.12 + reloader 2.2 installed; ClusterSecretStore `aws-secrets-manager` (Pod Identity, read scoped to `er/*`).*
  - [x] Probe (2026-10-10): ExternalSecret synced an SM entry; editing it rolled the annotated Deployment (generation 1→2, new pod saw the new value) — restart observed, not assumed.
  - [x] §8.5 grep: the only cloud secrets are er/* entries created by this design; no committed dev value present (trivially — re-grep as real secrets land).
- [ ] **1.7 SES** (§7.5)
  - Domain identity verified (DKIM CNAMEs resolve); a pod sends a test mail via `ERSERVER_SMTP_URL` to a verified address and it arrives with DKIM pass.
  - Production-access request **filed** (not granted — filing is the DoD; dev runs in sandbox indefinitely).
- [x] **1.8 Observability floor** (§10.6 Phase 1) — *live 2026-10-10: Fluent Bit DaemonSet
  (aws-for-fluent-bit 0.2.0, runner-taint-tolerant) → `/er/dev/containers` (30d, §10.4);
  OTel collector gateway (contrib 0.161.0) → awsemf (`ER/Dev`, `/er/dev/metrics`) + awsxray;
  both via Pod Identity (envs/dev/observability.tf; shipper deliberately lacks
  CreateLogGroup). `make obs-up` codifies the pinned installs; config in
  infra/k8s/observability/. RED via the OTel operator's Python injection — er-platform's
  `otel.autoInstrument` flag (default off; ON for alice). One live finding: the documented
  `--reuse-values --set` flip drops new chart defaults, so the Instrumentation CR's
  endpoint rendered empty and the agent exported to localhost — fixed with a
  template-level endpoint fallback.*
  - [x] Collector gateway and log DaemonSet healthy; a test pod's stdout appears in CloudWatch — probe pod's marker line retrieved from `/er/dev/containers` stream `default.obs-probe-18.obs-probe-18` with k8s metadata attached.
  - [x] With the er-api image from Track A deployed as a smoke test: RED metrics for `/healthz` visible via auto-instrumentation — `ER/Dev http.server.duration` datapoints (60 req/min, avg 2.4 ms, the deliberate 404 as its own `http.status_code` series) and X-Ray trace summaries (`GET /healthz` 200, ~1 ms). Injection races the CR on first enable (webhook `failurePolicy: Ignore`) — a `rollout restart` after the flag lands picks it up.

**Phase 1 exit:** a smoke `er-api` pod is reachable at a tailnet hostname with TLS, its
logs and metrics are visible, and its secrets came from Secrets Manager.

---

## Phase 2 — Developer environments and the Job launcher (needs: Phase 1, Track A, D3)

The heart of the migration. 2.3 is the largest single piece of work in the plan.

- [x] **2.1 `er-platform` chart** (§12, §14) — dev-up green 2026-10-10: all four pods
  Running first try; dispatcher init-gate held (blocked until the API answered, observed
  again on every resume); drizzle hook ran; ExternalSecrets synced; EFS mounted by API and
  dispatcher with drops visible to runner Jobs.
  - API, dispatcher, web deploy; dispatcher has `replicas: 1`, `strategy: Recreate`, and an init container gating on `/healthz` — kill the API and watch the dispatcher init **block** (§2 boot order).
  - The drizzle pre-upgrade hook Job ran (`drizzle.__drizzle_migrations` matches `_journal.json`); `ensure_schema` completed on API boot.
  - API and dispatcher pods both mount EFS at config root and drop root (§6.2) — `exec` and `touch` a file from the API, read it from the dispatcher.
- [x] **2.2 `er-dev-namespace` chart + lifecycle targets** (§12, §17 Phase 2) — *live
  2026-10-10: `make dev-up DEV=alice` from nothing; org auto-provisioned through the
  launcher onto the dev lake; cross-namespace Postgres probe FAILED OPEN until the Auto
  Mode Network Policy Controller ConfigMap was applied (infra/k8s/network-policy-controller.yaml
  — §8.5's predicted silent failure, found by the probe), then BLOCKED as designed.*
  - `make dev-up DEV=alice` → login at `alice.dev.<domain>` over the tailnet, create an org, submit `run_all_full`, run completes.
  - `er maintain` succeeds — the `max_locks_per_transaction=1024` flag took effect (the operation that fails at 64).
  - `make dev-suspend` → Karpenter reclaims the app node and `pg_stat_activity` on the (stopped) DB path shows nothing held; resume → golden-record counts and snapshot history unchanged (PVC survived).
  - From alice's namespace, a connection to bob's Postgres service **fails** — NetworkPolicy enforcing, which proves the CNI policy agent is actually on (§8.5).
  - `make dev-down` → PVC gone, S3 prefix empty, secrets deleted.
- [x] **2.3 Runner NodePools + the Kubernetes Job launcher + its coupled set** (§5.1, §5.3, §6, §10.2, §15) — *first launched runs green 2026-10-10 (provision 77s pod-to-complete on a fresh NVMe node; train succeeded; post-train imports ingest). Live incident: the §12 count/jobs.batch=4 quota filled with TTL-lingering finished Jobs and a launch 403'd into a stranded claim — dispatcher restart requeued it exactly as the reconcile path was designed to; fixed by TTL 3600→600, quota 4→8, and a bounded, logged quota-wait in the launcher. error_class fidelity degrades when WhenEmpty-30s reclaims the node before the log tail — closed 2026-10-11: the runner now files its terminal record on its own job row (`progress.result`) and the dispatcher falls back to it when the tail yields no result line.*
  - One Job per run; on a deliberate config error (engine exit 2), **exactly one pod** is ever created (`backoffLimit: 0` held).
  - `df -h /app/.tmp` inside a runner shows instance-store NVMe, not the root filesystem; the pod carries `requests.ephemeral-storage` and the `emptyDir` sizeLimit.
  - Runner pods carry `karpenter.sh/do-not-disrupt`; the node empties ~30s after the run.
  - Progress: visible in the job-detail UI during a run, **and still updating after the dispatcher is restarted mid-run** (the D3 design's whole point).
  - One trace spans BFF → API → queue wait → Job pod → every stage → dbt, including the final stage and exit status (`force_flush` held).
  - Per-run sizing rides the job row, not `orgs.env`; the Job's cpu/memory/threads/ephemeral match the record-count class (§6.5).
  - **Measurement artifact:** cold-node pull time recorded in §18.16 — it decides whether §11.1's image-split rung happens (spawn it as a follow-up task if pull time is unacceptable).
- [x] **2.4 Idle-suspend CronJob** (§5.2) — *built 2026-10-10 in er-dev-namespace:
  a `*/15` CronJob runs a psycopg script (er-api image) that evaluates the §5.2
  predicate over `ERSERVER_DSN` and scales deployments + er-postgres to 0 via the
  API scale subresource (namespace-scoped Role). helm lint/template + kubeconform
  clean; `--dry-run=server` against er-dev accepted all five objects with no PSS
  warnings.* **Live-observed 2026-10-11:** with `max(last_seen_at)` > 4h old and no
  active jobs, the tick scaled alice's deployments and er-postgres to 0 unattended
  (found suspended on return; DB re-check confirmed the predicate inputs). Bonus
  observation: a half-resume (Postgres up, deployments still 0 after a `dev-resume`
  aborted on an expired SSO token) was re-suspended by the next tick — the predicate
  evaluates and completes the suspend rather than leaving the half-state running.
  - A namespace with `last_seen_at` > 4h old and no jobs suspends on the next tick ✓ (2026-10-11); a namespace with a **running job does not**, regardless of session age — the job-guard clause remains untested live (needs a run in flight at a tick).
- [ ] **2.5 The two paranoia checks** (§17 Phase 2)
  - [x] PII grep (2026-10-10, with a positive control — 19 shipped runner-log events in the
    window): seeded name, email, and phone all absent from a completed run's shipped logs.
  - [ ] A spill-heavy run (10M-scale fixture) completes without eviction — attended run
    started 2026-10-11 (org `spill10m`, 10M-record corpus synced to the drop dir, class L).
    **Blocked on an account quota, not code:** a fresh account caps *All Standard Spot*
    (`L-34B43A08`) and *On-Demand Standard* (`L-1216C47A`) at 8 vCPU each, and a class-L
    node is 16 — Karpenter churned NodeClaims with `VcpuLimitExceeded` and the runner sat
    `Pending`. Both quotas requested 8→64 (us-east-2); run proceeds on approval. Documented
    in infrastructure.md §5. This also sets up the idle-suspend job-guard observation (2.4):
    the dispatcher kept the job active throughout the wait without the idle tick suspending it.

**Phase 2 live evidence (2026-10-10):** org auto-provision → three imports → train →
`run_all_full` (exit 0) all through launched Jobs on NVMe runner nodes; a provision ran
pod-to-complete in 77s on a fresh node; `lake_maintain` succeeded (the max_locks proof);
suspend reclaimed the app node and resume restored the stack with the lake untouched;
32 lake objects under the tenant prefix on er-dev-lake. The 4h idle-suspend fired
unattended on 2026-10-11 (2.4 closed, job-guard clause still unobserved). The §17
checks that remain are the EFS first recovery point, the first CUR file, cost-tag
activation (keys not yet surfaced in billing), and the 10M spill run.

**Phase 2 exit:** all nine §17 Phase 2 checks pass in a fresh namespace created from
nothing by `make dev-up`.

---

## Track S — SSO (registrations after D2; implementation after 2.1)

Design: [frontend-design.md](../../frontend-design-system/references/frontend-design.md) §2.4. Zero erserver changes.

- [ ] **S.1 Provider registrations** (start early — all three have human lead time)
  - Google: client created, consent-screen/branding verification **submitted**; Entra: single registration, `AzureADandPersonalMicrosoftAccount`, v2 tokens; Salesforce: one Connected App registering `openid email profile api refresh_token`.
  - Redirect URIs registered exactly (no wildcards exist): each dev hostname + the prod placeholder.
  - Three client-ID/secret pairs landed in the `er/{env}/{ns}/erweb` secret (infrastructure §9).
- [ ] **S.2 Implementation**
  - `identities` table migrated; `password_hash` nullable; `PUBLIC_PATHS` + `/api/auth/sso`.
  - Invite accepted via "Continue with Google" creates user + identity + membership and **no password**; the same user then logs in via Google into the ordinary `er_session` cookie.
  - SSO login with no identity row and no invite is **rejected** — and specifically: create a password user, then SSO-login with the same email at the IdP → rejected, not linked (the no-auto-link rule, tested as a negative).
  - Subjects keyed per the §2.4 table (`sub` / `tid:oid` / `orgId:userId`) — assert in a unit test, not by inspection.
  - Password login unchanged; a signed-in user links a provider from settings and the row appears.
  - The dangling `/reset` page exists and the emailed reset token round-trips.
- [ ] **S.3 Onboarding copy** — the Salesforce admin-install requirement (Sept 2025 restriction) documented where a customer admin will actually see it.

**Track S exit:** a fresh invite is accepted end-to-end with each of the three providers
against a dev namespace, and the negative tests (no invite, email collision) both reject.

---

## Phase 3 — Prod (needs: the prod gate, Phase 2)

- [ ] **3.1 Prod network + EKS + Aurora** (§5, §7.1)
  - Aurora Serverless v2 with the cluster parameter group; `er maintain` against Aurora succeeds (the `max_locks` proof, again — different mechanism than dev's `-c` flag). Single-instance since #1096, so activating that static parameter costs an outage rather than a failover. Since #1573 the group carries no override: at Aurora's 2,000 connections the default 64 already sizes the shared lock table past dev's 1024, and the override held the Serverless v2 floor at 2 ACU.
  - Every DSN carries `sslmode=verify-full` and connects — which first requires the CA bundle in the images (§18.15; expect an image change).
  - 14-day PITR confirmed on, from the API (owner confirmed this retention on 2026-11-08 in #553's production build-out).
- [ ] **3.2 Prod lake + scoped CloudTrail** (§7.3)
  - SSE-KMS under the prod CMK; TLS-only bucket policy (plain HTTP probe fails).
  - Data events: a read on the prod prefix produces an event; a write does not; a nonprod-bucket read does not. Probe all three.
  - Lifecycle: noncurrent versions 30d, incomplete multipart 7d — read back from the API.
- [ ] **3.3 Prod edge** (§4.1)
  - Internet-facing ALB + WAF; a synthetic single-IP flood against `/api/auth/login` gets rate-limited at the configured threshold while a second IP's legitimate login succeeds.
- [ ] **3.4 Refresh path + spot resilience** (§13, §17 Phase 3)
  - ~~`make refresh-dev` completes~~ — decided against (#561): no production customer records in dev namespaces.
  - Terminate or drain a runner node mid-job and the job completes. This is the test that validates the spot pricing assumption in §16. **Done on er-dev (#561):** a drained `ingest` pod was requeued without spending a try, ran on a fresh spot node, and the job succeeded.
- [ ] **3.5 Prod deploy path** (§14.2)
  - A deploy referencing a tag is refused; a digest not yet replicated blocks; the replicated digest deploys. All three cases exercised.
  - Re-run the full §17 Phase 0 SCP probes against the now-existing prod lake.

**Phase 3 exit:** a real tenant's run completes in prod. (The refresh-dev half was
decided against in #561.)

---

## Phase 4 — Hardening and the audit run-up (end state)

- [ ] **4.1 Retire both static credentials** (§9.2, §9.3, §18.17 — ship together)
  - S3: DuckDB `credential_chain` + boto3 default chain via IRSA; `tests/unit/test_dbt_profiles.py` still holds the three config sites identical.
  - Email: `mailer.py` ported to the SES API under IRSA; invites and password resets still deliver.
  - The check that makes it real: `aws iam list-users` / `list-access-keys` in the account returns **zero** service users — §8.1's claim becomes unconditional.
- [x] **4.2 Per-tenant runner ServiceAccounts** (§6.4) — [runner isolation 42880252276](https://github.com/athvin/entity-resolution-engine/actions/runs/42880252276) passed in dev and prod on 2026-11-10 after #1079 repaired development schema validation. Both fixture tenants in each environment passed own-prefix put/get/list and AccessDenied for foreign put/get/list/delete and bucket-root listing; Jobs and ConfigMaps were cleaned up. Strict validation and permission assertions were unchanged. Implementation and regression coverage: #550 / #1027; final live evidence is recorded in #1027's ledger.
- [ ] **4.3 Observability completion** (§10.6 Phase 4) — dashboards for the backend-design §14 metric list; alerts on queue depth, eviction/OOM counts, spot interruption rate, `ProdAdmin` assumption (§8.6); `ER_PROFILE_*` as span events.
- [ ] **4.4 Audit artifacts with teeth** (§8.6)
  - A full Aurora **restore test performed and its record written** — a backup never restored is a finding.
  - GuardDuty on in prod; break-glass procedure documented and walked through once.
  - The point-in-time SOC 2 set: policies, risk assessment, subprocessor inventory (Anthropic + the three IdPs' DPAs), vendor assessments.
  - The §16.3 monthly cost queries run once for real: per-tenant cost, cost-per-million-records, failed-run spend.

**Plan exit:** 4.1's zero-keys check passes, 4.4's restore record exists, and every §17
behavioural check — Phases 0 through 3 — has been re-run green within the last month.

---

## Standing rules while executing

1. **`make check` and the e2e tiers gate every merge** that touches images,
   compose, or the S3 config sites — the fast tiers pass while integration fails
   (established project history; see memory/CI notes).
2. **Measurements before scaling decisions**: §18.2 (thread knee) before widening the class
   ladder; §18.16 (pull time) before image surgery; §18.4 (telemetry volume) before
   widening the CloudTrail scope.
3. **When a task fails its acceptance criteria**, the fix goes through the design doc
   first if the design was wrong — this file never silently diverges from
   infrastructure.md.
