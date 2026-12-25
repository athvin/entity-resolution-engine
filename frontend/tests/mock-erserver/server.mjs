/**
 * Mock erserver for the fast Playwright tier. The BFF's server-side fetches point
 * here via ERSERVER_BASE_URL=http://localhost:8010, because browser-level route
 * interception can never see BFF→erserver traffic.
 *
 * Deterministic fixtures (fixed dates, fixed ids) with just enough in-memory
 * state for the flows under test: cursor pagination over golden records, job
 * cancel/resume, and the provision lifecycle (provisioning → active on the
 * second poll). POST /__reset restores the initial state between suites.
 */
import { createHash } from "node:crypto";
import { appendFileSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import http from "node:http";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { encodeAccountGolden, encodePersonGolden } from "./arrow.mjs";
import { generatedResponse } from "./generated-fallback.mjs";
import { handleOidc } from "./oidc.mjs";
import { parse as parseYaml, parseDocument } from "yaml";

const PORT = Number(process.env.MOCK_ERSERVER_PORT ?? 8010);

/**
 * The write log the contract gate reads (#1354): every JSON response this mock
 * sends to a write, one line each. Off unless `MOCK_WRITE_LOG` names a file;
 * the functional tier's config sets it, and its global teardown checks every
 * line against the API contract (`tests/support/contract-shape.ts`). Emptied
 * at startup, so a run is checked against its own writes only.
 */
const WRITE_LOG = process.env.MOCK_WRITE_LOG;
const WRITE_METHODS = new Set(["POST", "PUT", "PATCH", "DELETE"]);
if (WRITE_LOG) writeFileSync(WRITE_LOG, "");

const GIVEN = ["Ada", "Grace", "Alan", "Edsger", "Barbara", "Donald", "Radia", "Vint"];
const FAMILY = ["Lovelace", "Hopper", "Turing", "Dijkstra", "Liskov", "Knuth", "Perlman", "Cerf"];

function goldenRecord(index) {
  const id = `01jm0e${String(index).padStart(6, "0")}`;
  const given = GIVEN[index % GIVEN.length];
  const family = FAMILY[Math.floor(index / GIVEN.length) % FAMILY.length];
  return {
    id,
    given_name: given,
    family_name: family,
    email: `${given.toLowerCase()}.${family.toLowerCase()}${String(index)}@example.test`,
    phone_e164: `+1415555${String(1000 + index)}`,
    addr_number: String(100 + index),
    addr_street: "Market St",
    addr_unit: null,
    addr_city: "San Francisco",
    addr_region: "CA",
    addr_postal: "94103",
    birth_date: "1970-01-01",
    survivorship_version: 1,
    assembled_at: "2026-09-24T06:01:00Z",
    created_at: "2026-09-24T06:01:00Z",
    updated_at: "2026-09-24T06:01:00Z",
  };
}

const COMPANIES = [
  "Acme Inc.",
  "Globex Corporation",
  "Initech",
  "Umbrella Corp",
  "Hooli",
  "Stark Industries",
  "Wayne Enterprises",
  "Wonka Industries",
];

/** An Account/Org golden record, as an `entity_type: account` org's read API
 * returns it: company_name/domain in place of the person given/family/email. */
function accountGoldenRecord(index) {
  const id = `01jm0a${String(index).padStart(6, "0")}`;
  const company = COMPANIES[index % COMPANIES.length];
  const slug = company.toLowerCase().replaceAll(/[^a-z0-9]+/g, "");
  return {
    id,
    company_name: company,
    domain: `${slug}.example`,
    phone_e164: `+1415555${String(2000 + index)}`,
    addr_street: `${String(100 + index)} Market St`,
    addr_city: "San Francisco",
    addr_region: "CA",
    addr_postal: "94103",
    survivorship_version: 1,
    assembled_at: "2026-09-24T06:01:00Z",
    created_at: "2026-09-24T06:01:00Z",
    updated_at: "2026-09-24T06:01:00Z",
  };
}

/**
 * A standardized source record, as `GET /v1/orgs/{org}/records` returns it.
 * Derived from the key so any pair the review fixtures name resolves, and the
 * two sides differ in exactly the fields the compare grid should highlight:
 * the crm side carries a nickname and no unit, webforms/billing the formal
 * name and a unit.
 */
function sourceRecord(recordKey) {
  const [system = "crm", recordId = "0"] = recordKey.split(":");
  const digits = Number(recordId.replace(/\D/g, "") || "0");
  const formal = system === "crm";
  const given = formal ? "Bob" : "Robert";
  const family = FAMILY[digits % FAMILY.length];
  return {
    record_key: recordKey,
    source_system: system,
    source_record_id: recordId,
    attributes: {
      given_name: given,
      family_name: family,
      email: `r.${family.toLowerCase()}@example.test`,
      phone_e164: `+1415555${String(1000 + digits)}`,
      addr_number: String(100 + digits),
      addr_street: "Market St",
      addr_unit: formal ? null : "4B",
      addr_city: "San Francisco",
      addr_region: "CA",
      addr_postal: "94103",
      birth_date: "1970-01-01",
      email_valid: true,
      phone_valid: formal ? null : true,
      updated_at_source: formal ? "2026-09-01T00:00:00Z" : "2026-09-20T00:00:00Z",
    },
  };
}

const encodeCursor = (snapshot, key) =>
  Buffer.from(JSON.stringify({ s: snapshot, k: key })).toString("base64url");
const decodeCursor = (cursor) => JSON.parse(Buffer.from(cursor, "base64url").toString());

/**
 * The compiled graph of each kind, as the real server's `dags` module declares
 * it (batch-orchestration-design §3.5). Linear here because the real graphs are
 * linear apart from the teardown edge, and a mock that invented a diamond would
 * be claiming something about the server that is not true.
 */
const MOCK_STAGES = {
  // The compiled graphs' task order (`er-server/src/dags/mod.rs`), `golden`
  // included: it is its own task between `reconcile` and `assemble`.
  run_all_full: [
    "init",
    "ingest",
    "standardize",
    "match",
    "reconcile",
    "golden",
    "assemble",
    "finish",
  ],
  run_all_incremental: [
    "init",
    "ingest",
    "standardize",
    "match",
    "reconcile",
    "golden",
    "assemble",
    "finish",
  ],
  correct: ["init", "reconcile", "golden", "assemble", "finish"],
  lake_maintain: ["reconcile_schema", "maintain"],
  lake_migrate: ["reconcile_schema"],
  profile: ["reconcile_schema", "profile"],
  train: ["reconcile_schema", "train", "register_model"],
  apply_corrections: [
    "drain_actions",
    "init",
    "apply_staged",
    "reconcile",
    "golden",
    "assemble",
    "settle_actions",
    "write_back_scan",
    "emit_write_back",
    "finish",
  ],
  apply_approved: ["stage_approved"],
};

/**
 * The orgs whose submitted jobs RUN (#1345).
 *
 * Everywhere else a submitted job stays queued, which several journeys rely on:
 * an in-flight job is what disables Run-now. In these orgs a submitted job
 * advances one task per GET of its ledger, so the run page's rail has a real
 * progression to follow, in order, with no clock. It stops at `succeeded`,
 * and a terminal job's ledger is no longer polled, so nothing spins forever.
 */
const WATCH_ORGS = new Set(["watch-dev", "watch-ios", "watch-android"]);

/**
 * The first-results orgs (#1350). Each is a fresh tenant whose deliveries are in
 * and whose model is trained, so its dashboard is the onboarding checklist with
 * "Run full resolution" armed. A full run started there advances as a watch
 * org's does (it joins `WATCH_ORGS`), and when it succeeds the tenant has its
 * first results: the metrics, one succeeded run, and close calls to review.
 *
 * One per device project AND per retry: a first run happens once, so a retry
 * of a journey that got as far as running it needs a tenant that has not.
 */
const FIRST_RUN_ORGS = ["dev", "ios", "android"].flatMap((device) =>
  [0, 1, 2].map((retry) => `first-${device}-${String(retry)}`),
);
for (const org of FIRST_RUN_ORGS) WATCH_ORGS.add(org);

/** What a first-run org's first full run produces. The figures agree: 470
 * records in 210 groups fold 260 away, and 1,200 in leaves 940 out. */
const FIRST_RESULTS = {
  records: 1200,
  entities: 940,
  duplicate_groups: 210,
  records_in_duplicate_groups: 470,
  open_reviews: 18,
};

/** The run ledger row a first full run leaves behind. */
function firstRun(id) {
  return {
    id,
    mode: "full",
    status: "succeeded",
    started_at: "2026-11-28T10:00:00Z",
    ended_at: "2026-11-28T10:03:12Z",
    model_version: "mv-2026-11-28",
    rebuild_reason: "initial",
    auto_merged_pairs: 190,
  };
}

/**
 * A tour founder (#1406): an org founded at test time whose name starts
 * `tour-` (or `tourfail-`, whose sample run fails). The founder tour loads the
 * Meridian sample through the real source wizard; here its upload's run
 * advances one task per poll of its ledger, as a watch org's jobs do, and
 * lands results when it finishes. A `tourfail-` run ends failed instead, with
 * the reason a real engine failure carries.
 */
function isTourOrg(org) {
  return org.startsWith("tour-") || org.startsWith("tourfail-");
}

/** What the founder tour's sample run leaves behind (#1406): about the 198
 * records the sample holds, folded into groups, with close calls to decide. */
function tourResults(state, org, id) {
  state.golden[org] = Array.from({ length: 9 }, (_, index) => goldenRecord(index));
  state.reviews[org] = Array.from({ length: 3 }, (_, index) => ({
    id: `01jmtour${org.replace(/[^a-z0-9]/g, "").slice(-8)}r${String(index)}`
      .padEnd(26, "0")
      .slice(0, 26),
    subject_type: "pair",
    rec_a_key: `meridian_sample:A-000${String(index + 1)}`,
    rec_b_key: `meridian_sample:A-000${String(index + 3)}`,
    entity_id: null,
    reason: "gray_band",
    match_probability: 0.72 + index * 0.04,
    waterfall: { gamma_phone: 1, mw_phone: 1.4, mw_domain: -0.6, match_weight: 0.8 },
    status: "open",
    first_seen_run_id: id,
    last_seen_run_id: id,
    resolved_by: null,
    resolved_at: null,
  }));
  state.metrics[org] = {
    records: 198,
    entities: 171,
    duplicate_groups: 24,
    records_in_duplicate_groups: 51,
    open_reviews: 3,
    snapshot: 2,
  };
  state.runs[org] = [firstRun(id)];
}

/**
 * The configuration a real org is provisioned with: er-server seeds a starter
 * configuration as version 1 (the public guide's "seeds a starter
 * configuration"), so the source wizard has a base to add a source to. Until
 * #1406 the mock seeded nothing for an org created at runtime, which no real
 * org can be.
 */
function starterConfig(org) {
  return {
    version: 1,
    yaml: `tenant: ${org}\nthresholds:\n  auto_merge: 0.95\n  review_low: 0.60\n`,
    config_hash: `starter-${org}`,
    state: "published",
    tier: null,
    created_by: "operator",
    created_at: "2026-09-21T12:00:00Z",
    published_at: "2026-09-21T12:00:00Z",
  };
}

/** A first-run org's fixture job id: the org's letters, padded to 26. */
function firstJobId(org, tag) {
  return `01jmfirst${org.replace(/[^a-z0-9]/g, "")}${tag}`.padEnd(26, "0").slice(0, 26);
}

/** A fixture job row in a first-results org. */
function firstJob(org, tag, kind, jobState, extra = {}) {
  return {
    id: firstJobId(org, tag),
    org_id: org,
    kind,
    params: {},
    state: jobState,
    priority: 0,
    idempotency_key: null,
    run_id: null,
    attempt: 1,
    max_attempts: 3,
    error_class: null,
    error_detail: null,
    ...extra,
  };
}

/**
 * Where a failed fixture job failed, when its error says so. Without an entry a
 * failed job fails at its last body task, the one before the teardown.
 */
const FAILED_AT = { "01jm000000000000000000000b": "assemble" };

/** The compiled graph's teardown task, which runs even after the body fails
 * (`dags/tasks.rs`, `Finish`: a failed run's `runs` row must still close). */
const TEARDOWN_TASK = "finish";

/**
 * Register the `apply_corrections` job a steward write hands its staged actions
 * to (`apply_now`), as er-server does, and say what lands when it succeeds.
 *
 * In a watch org the job runs, one task per ledger poll, and `apply` runs when
 * it succeeds. Elsewhere nothing runs: the job is born succeeded and nothing
 * changes, because the mock does not model a reconcile outside the watch orgs.
 * Those orgs are shared by journeys running in parallel on all three device
 * projects, and one that changed membership would race the others. Born
 * succeeded rather than queued, so it never holds the org's writer slot that
 * Run-now waits on.
 */
/** A new job's timestamps: the contract's Job requires both (#1354). */
function jobTimestamps() {
  const now = new Date().toISOString();
  return { created_at: now, updated_at: now };
}

function registerApplyJob(org, apply) {
  const id = `01jmapply${String(Object.values(state.jobs).flat().length).padStart(4, "0")}`;
  const watched = WATCH_ORGS.has(org);
  (state.jobs[org] ??= []).unshift({
    id,
    org_id: org,
    kind: "apply_corrections",
    params: { skip_ingest: true },
    state: watched ? "queued" : "succeeded",
    priority: 0,
    idempotency_key: null,
    run_id: watched ? null : id,
    attempt: watched ? 0 : 1,
    max_attempts: 3,
    error_class: null,
    error_detail: null,
  });
  if (watched) {
    state.advancing[id] = -1;
    state.pendingApplies[id] = apply;
  }
  return id;
}

/** The entity in `org` that holds `recordKey` right now, if any. */
function entityHolding(org, recordKey) {
  for (const row of state.golden[org] ?? []) {
    const detail = entityDetail(org, row.id);
    if (detail?.members.some((member) => member.record_key === recordKey)) return row.id;
  }
  return null;
}

/**
 * Merge the entities holding `keys` into the one holding `survivorKey`, as the
 * next reconcile would: the survivor absorbs their members and records a
 * `member_added` event for them; each absorbed entity is retired into it.
 */
function applyMerge(org, survivorKey, keys, runId) {
  const survivor = entityHolding(org, survivorKey);
  if (!survivor) return;
  const target = `${org}/${survivor}`;
  for (const key of keys) {
    const other = entityHolding(org, key);
    if (!other || other === survivor) continue;
    const moving = entityDetail(org, other)?.members ?? [];
    (state.absorbed[target] ??= []).push(...moving);
    state.mergedInto[`${org}/${other}`] = survivor;
    (state.entityEvents[target] ??= []).push({
      id: `01jmmerge${runId.slice(-8)}${String(state.entityEvents[target].length)}`,
      run_id: runId,
      event_type: "member_added",
      details: { member_keys: moving.map((member) => member.record_key).sort() },
      occurred_at: "2026-11-28T12:00:00Z",
    });
  }
}

/**
 * Apply an unmerge as the next reconcile would: the split-off keys leave the
 * entity, and the entity's history gains the reconciler's own event for it.
 */
function applySplit(key, records, runId) {
  const extracted = (state.unmerged[key] ??= new Set());
  for (const record of records) extracted.add(record);
  (state.entityEvents[key] ??= []).push({
    id: `01jmsplit${runId.slice(-8)}${String(state.entityEvents[key].length)}`,
    run_id: runId,
    event_type: "member_removed",
    details: { member_keys: [...records].sort(), cause: "recluster" },
    occurred_at: "2026-11-28T12:00:00Z",
  });
}

/** The finished run every watch org starts with (the finished-run baseline). */
const WATCH_DONE_JOB = "01jmwatchd0ne0000000000001";

/** The tasks that run in the dispatcher rather than a pod (§3.6). */
const MOCK_CONTROL_TASKS = new Set([
  "register_model",
  "drain_actions",
  "settle_actions",
  "emit_write_back",
  "create_catalog",
  "activate",
  "stage_approved",
]);

/**
 * How long each task took, in seconds, so a finished ledger has a shape to
 * replay: the match is the long one, as it is on a real corpus. A task not
 * listed takes four seconds. Deterministic, for the visual baselines.
 */
const MOCK_TASK_SECONDS = {
  reconcile_schema: 2,
  init: 3,
  ingest: 12,
  standardize: 41,
  match: 108,
  reconcile: 22,
  golden: 15,
  assemble: 9,
  finish: 2,
  train: 96,
  register_model: 1,
  drain_actions: 1,
  apply_staged: 6,
  settle_actions: 1,
  write_back_scan: 5,
  emit_write_back: 1,
  profile: 18,
  maintain: 30,
};

/** How long `match` waited for a machine once ready: the one wait worth saying. */
const MOCK_WAIT_SECONDS = { match: 48 };

const MOCK_RUN_START = Date.parse("2026-01-01T00:00:00Z");

/**
 * The score histogram and cluster sizes for an org's metrics (#1523). The
 * groups are mostly pairs with a thinning tail, as real corpora are: every
 * group starts as a pair, then half of the largest groups gain a record, then
 * half of those, until the grouped records are all placed; a lone group left
 * at the top takes the rest. The scores sit at or above the 0.60 review floor
 * every fixture config uses: the links that hold the groups together at 0.95
 * and above, and a thin band of close calls between, so the threshold editor
 * has both a cliff and a gray band to show.
 */
function mockDistributions(m) {
  const sizes = new Map();
  const singletons = m.entities - m.duplicate_groups;
  if (singletons > 0) sizes.set(1, singletons);
  if (m.duplicate_groups > 0) {
    let surplus = m.records_in_duplicate_groups - 2 * m.duplicate_groups;
    sizes.set(2, m.duplicate_groups);
    let level = 2;
    let eligible = m.duplicate_groups;
    while (surplus > 0) {
      if (eligible === 1) {
        sizes.set(level, sizes.get(level) - 1);
        sizes.set(level + surplus, (sizes.get(level + surplus) ?? 0) + 1);
        break;
      }
      const n = Math.min(Math.max(1, Math.floor(eligible / 2)), surplus);
      sizes.set(level, sizes.get(level) - n);
      sizes.set(level + 1, (sizes.get(level + 1) ?? 0) + n);
      surplus -= n;
      eligible = n;
      level += 1;
    }
  }
  const links = Math.max(0, m.records_in_duplicate_groups - m.duplicate_groups);
  const scores = Array.from({ length: 100 }, (_, i) => {
    let pairs = 0;
    if (i >= 95) pairs = Math.round((links * [10, 15, 20, 25, 30][i - 95]) / 100);
    else if (i >= 60) pairs = (i * 7) % 5 === 0 ? 2 : (i * 3) % 4 === 0 ? 1 : 0;
    return { lower: i / 100, upper: (i + 1) / 100, pairs };
  });
  return {
    snapshot: 12,
    scores,
    cluster_sizes: [...sizes.entries()]
      .filter(([, entities]) => entities > 0)
      .sort(([a], [b]) => a - b)
      .map(([size, entities]) => ({ size, entities })),
  };
}

/**
 * What a finished task reports, in the server's own shapes
 * (`er-server/src/dags/tasks.rs`): `counters` as each body writes them, and
 * `output` as `er-dag` serializes it — a lake hand-off as
 * `{ edge, snapshot_end, rows }`, a plan as `{ plan, doc }`. The BFF narrows
 * both (`lib/domain/task-facts.ts`), so the mock serves them raw, as the
 * server does, including fields the BFF must drop.
 */
function mockReport(job, task) {
  const mode = job.kind === "run_all_incremental" ? "incremental" : "full";
  const lake = (edge) => ({ edge, snapshot_end: 12, rows: 0 });
  switch (task) {
    case "init":
      return {
        counters: {
          deliveries: job.kind.startsWith("run_all") ? 2 : 0,
          members: 1,
          promoted: false,
        },
        output: {
          plan: "run_plan",
          doc: {
            mode,
            rebuild_reason:
              job.kind === "correct" || job.kind === "apply_corrections" ? "correction_pass" : null,
            model_version: "trained-01jm000000000000000000000a",
            tf_snapshot_id: "tf-1",
            lexicon_hash: null,
            snapshot_start: 11,
            run_at: "2026-01-01 00:00:00",
            corpus_records: 812,
          },
        },
      };
    case "ingest":
      return { counters: { deliveries: 2 }, output: lake("landed") };
    // What each pipeline step recorded (#1526). The figures agree with the
    // plan's 812-record corpus: 812 records cleaned, cluster folds them into
    // 700 entities, one golden record each.
    case "standardize":
      return { counters: { rows: 812 }, output: lake("standardized") };
    case "match":
      return {
        counters: {
          mode,
          members: 1,
          segment: null,
          pairs_stored: 260,
          pairs_auto_merge: 190,
        },
        output: lake("scored"),
      };
    case "reconcile":
      return {
        counters: {
          records: 812,
          entities: 700,
          multi_record_entities: 90,
          links: 190,
          links_cut: 2,
          never_unsatisfiable: 0,
        },
        output: lake("resolved"),
      };
    case "golden":
      return { counters: { golden_records: 700 }, output: lake("golden") };
    case "assemble":
      return { counters: { open_reviews: 14 }, output: lake("assembled") };
    case "finish":
      return {
        counters: {},
        output: {
          plan: "finish_report",
          doc: {
            settled: "closed",
            entity_counts: [
              { event_type: "created", n: 3 },
              { event_type: "member_added", n: 2 },
              { event_type: "merged", n: 1 },
            ],
            snapshot: 12,
          },
        },
      };
    case "train":
      return {
        counters: {
          labels_used: 24,
          em_sessions: 2,
          em_converged: true,
          em_max_iterations: 14,
          em_not_converged: [],
          levels_fully_measured: false,
          levels_defaulted: ["family_name / exact (m and u)"],
          full_agreement_bits: 41.6,
          bits_per_field: ["email 22.3 bits", "family_name 11.2 bits", "phone 8.1 bits"],
          assumed_scale_diverges: false,
          // One trace per session; the slower one took the 14 iterations above
          // (the initial state and 13 steps).
          em_convergence: [
            {
              rule: "l.email = r.email",
              changes: [
                0.31, 0.12, 0.054, 0.023, 0.011, 0.0052, 0.0024, 0.0011, 0.00052, 0.00024, 0.00011,
                0.000052, 0.000024,
              ],
            },
            {
              rule: "l.phone_e164 = r.phone_e164",
              changes: [0.22, 0.061, 0.014, 0.0033, 0.00078, 0.00018, 0.000043, 0.00001],
            },
          ],
        },
        output: { plan: "trained_model", doc: {} },
      };
    case "drain_actions":
      // The drained payloads ride this output on the server (`DrainedActions`):
      // exactly what the BFF must never pass to a viewer.
      return {
        counters: { drained: 1 },
        output: {
          plan: "drained_actions",
          doc: {
            action_ids: ["act-1"],
            actions: [{ id: "act-1", payload: { record_key: "crm:1" } }],
          },
        },
      };
    case "apply_staged":
      return { counters: { applied: 1 }, output: { plan: "applied_actions", doc: {} } };
    case "write_back_scan":
      return { counters: { write_back: 1 }, output: { plan: "write_back", doc: {} } };
    case "profile":
      return {
        counters: { columns_profiled: 8, rows_read: 812, findings: 2 },
        output: lake("profiled"),
      };
    default:
      return { counters: {}, output: lake(task) };
  }
}

/**
 * One job's task ledger, derived from the job's own state.
 *
 * Derived rather than stored on purpose: a stored ledger drifts from the job
 * row it describes, and a mock whose ledger disagreed with its job would be
 * the fabrication class this tier has been bitten by (see `JobRow.progress`).
 * A succeeded job has every task succeeded; a failed one fails at its last
 * stage with the job's own error class; a running one is mid-way.
 */
function mockTasks(job, clearedFrom, advancing) {
  const stages = MOCK_STAGES[job.kind];
  if (!stages) return [];
  // A queued job has no ledger yet: the server writes every task row in one
  // transaction when the job is planned at dispatch (`taskpg::plan`), so until
  // then there is nothing to read. This mock used to return a two-thirds-done
  // ledger for a job that had not started.
  if (job.state === "queued") return [];
  const cleared = clearedFrom?.[job.id];
  const clearedAt = cleared ? stages.indexOf(cleared) : -1;
  // Where the run has got to. A cleared job is back at the cleared task; a
  // watch-org job is wherever its polls have moved it.
  const failedAt =
    FAILED_AT[job.id] !== undefined
      ? stages.indexOf(FAILED_AT[job.id])
      : stages.at(-1) === TEARDOWN_TASK
        ? stages.length - 2
        : stages.length - 1;
  const frontier =
    clearedAt >= 0
      ? clearedAt
      : job.state === "succeeded"
        ? stages.length
        : job.state === "failed"
          ? failedAt
          : job.state === "canceled"
            ? stages.length - 1
            : typeof advancing?.[job.id] === "number"
              ? advancing[job.id]
              : Math.min(2, stages.length - 1);
  // Each task's stamps, laid end to end from a fixed start: a replay of a
  // finished mock run has the shape of a real one.
  let clock = MOCK_RUN_START;
  const stamps = stages.map((task) => {
    const wait = (MOCK_WAIT_SECONDS[task] ?? 0) * 1000;
    const ran = (MOCK_TASK_SECONDS[task] ?? 4) * 1000;
    const ready = new Date(clock).toISOString();
    const started = new Date(clock + wait).toISOString();
    clock += wait + ran;
    return { ready, started, finished: new Date(clock).toISOString() };
  });
  return stages.map((task, i) => {
    const settled = i < frontier;
    const isFrontier = i === frontier;
    let taskState = "none";
    if (settled) taskState = "succeeded";
    else if (isFrontier) {
      if (job.state === "failed") taskState = "failed";
      else if (job.state === "canceled") taskState = "canceled";
      else if (job.state === "succeeded") taskState = "succeeded";
      else taskState = "running";
    } else if (job.state === "failed" && clearedAt < 0) {
      // Past the failure, as the readiness evaluator propagates it
      // (`er-dag/src/readiness.rs`): the body's later tasks never run, and
      // the teardown runs anyway.
      taskState = task === TEARDOWN_TASK ? "succeeded" : "upstream_failed";
    }
    const launched = taskState !== "none" && taskState !== "upstream_failed";
    const finished = settled || taskState === "succeeded";
    const report = finished ? mockReport(job, task) : null;
    return {
      id: `${job.id}-${task}`,
      job_id: job.id,
      task_id: task,
      kind: MOCK_CONTROL_TASKS.has(task) ? "control" : "pod",
      state: taskState,
      try_number: 1,
      live: true,
      archived_reason: null,
      error_class: taskState === "failed" ? (job.error_class ?? "internal") : null,
      error_detail: taskState === "failed" ? (job.error_detail ?? null) : null,
      resource_class: MOCK_CONTROL_TASKS.has(task) ? null : "M",
      escalated_from: null,
      // An upstream-failed task never launched, so it has no stamps either.
      launches: launched ? 1 : 0,
      max_tries: 2,
      outcome: finished ? "done" : null,
      termination_reason: null,
      // The work order and pod identity the server serves and the BFF drops.
      input: launched ? { run_id: job.id, params: job.params ?? {} } : null,
      pod_name: launched && !MOCK_CONTROL_TASKS.has(task) ? `er-t-${task}-pod` : null,
      counters: report?.counters ?? null,
      output: report?.output ?? null,
      scheduled_at: launched ? stamps[i].ready : null,
      queued_at: launched ? stamps[i].ready : null,
      started_at: launched ? stamps[i].started : null,
      finished_at: finished ? stamps[i].finished : null,
    };
  });
}

/** Deterministic base fixtures — all timestamps fixed for visual snapshots. */
/** Salesforce merge previews (#993/#997): three for acme-dev — one awaiting a
 * reviewer, one with no score evidence, one an auto-approval rule decided and
 * the apply then merged. */
function seedMergePreviews() {
  const preview = (n, status, score, decidedBy) => ({
    id: `01jmprev${String(n).padStart(5, "0")}`,
    connection_id: "conn-prod",
    object: "Contact",
    entity_id: `ent-${String(n)}`,
    fingerprint: `v1:fp${String(n)}`,
    status,
    master_record_key: `crm:C-${String(100 + n)}`,
    member_count: 2,
    score,
    decided_by: decidedBy,
    lake_snapshot: 12,
    policy_revision: "pol-1",
    created_at: "2026-11-27T08:00:00Z",
  });
  const seeded = () => [
    preview(1, "planned", 0.982, null),
    preview(2, "planned", null, null),
    preview(3, "approved", 0.997, "policy:rule-1"),
  ];
  // acme-dev is render-only; the triage orgs (one per device project) take
  // the decisions, so parallel projects never race.
  return Object.fromEntries(
    ["acme-dev", "mutable-dev", "mutable-ios", "mutable-android"].map((org) => [org, seeded()]),
  );
}

/**
 * A Salesforce connection as `ConnectionItem` lists it: the settings er-server
 * builds from its provider-detail row, mirrored at the top level where the
 * pre-#1604 listing served them. Never the client id or secret.
 */
function sfConnection(id, name, host, extra = {}) {
  const instance_url = `https://${host}`;
  return {
    id,
    name,
    display_name: null,
    provider: "salesforce",
    directions: ["ingress", "egress"],
    settings: { instance_url, auth_kind: "client_credentials", api_version: "v62.0" },
    active: true,
    created_at: "2026-09-21T09:00:00Z",
    last_checked_at: null,
    last_check_ok: null,
    last_check_detail: null,
    instance_url,
    auth_kind: "client_credentials",
    api_version: "v62.0",
    ...extra,
  };
}

/** An S3 connection: non-secret settings only; the Salesforce fields are null. */
function s3Connection(id, name, extra = {}) {
  return {
    id,
    name,
    display_name: null,
    provider: "s3",
    directions: ["ingress", "egress"],
    settings: {
      bucket: "acme-tenant-drops",
      prefix: "tenants/acme",
      region: "us-east-1",
      role_arn: "arn:aws:iam::123456789012:role/er-ingest",
      external_id: `er-${id.slice(-12)}`,
    },
    active: true,
    created_at: "2026-09-21T09:30:00Z",
    last_checked_at: null,
    last_check_ok: null,
    last_check_detail: null,
    instance_url: null,
    auth_kind: null,
    api_version: null,
    ...extra,
  };
}

/**
 * A destination's delivery journal row (#1607), as `result_deliveries` holds
 * it: one result kind of one run. Rendered into er-server's `DeliveryItem` by
 * `deliveryItem`, which composes `location` and `manifest` from the bucket.
 */
function journalRow(binding, run_id, kind, fields = {}) {
  return {
    id: `01jmdeliv${binding.id.slice(-6)}${run_id.slice(-6)}${kind.slice(0, 5).padEnd(5, "0")}`,
    dataset_binding_id: binding.id,
    connection_id: binding.connection_id,
    run_id,
    kind,
    format: binding.format,
    snapshot: 3,
    config_version: 1,
    delivery_trigger: "after_run",
    state: "queued",
    attempts: 0,
    job_id: null,
    object_key: `tenants/acme/${binding.dataset}/${run_id}/${kind}.${binding.format}`,
    manifest_key: null,
    rows: null,
    bytes: null,
    sha256: null,
    error_class: null,
    error_detail: null,
    sent_at: null,
    created_at: "2026-09-22T09:05:00Z",
    updated_at: "2026-09-22T09:05:00Z",
    ...fields,
  };
}

/** What an STS refusal reads as once er-server keeps one line of it. */
const ACCESS_DENIED =
  "AccessDenied: User: arn:aws:sts::111122223333:assumed-role/er-api/er-server is not authorized to perform: sts:AssumeRole on resource: arn:aws:iam::123456789012:role/er-ingest";

/** acme-dev's destination: golden records and duplicate groups as Parquet. */
const ACME_DESTINATION = {
  id: "01jmbind000000000000000002",
  dataset: "default",
  connection_id: "01jmconn000000000000000004",
  format: "parquet",
};

export function initialState() {
  const state = {
    // `PATCH /v1/orgs/{org}/allowance` (#1651): org -> {plan, record_allowance}.
    // Absent means unlimited, as every fixture org is.
    allowances: {},
    sourceDrafts: new Map(),
    sourceActivations: new Map(),
    // Orgs whose first `POST /v1/orgs` fails, to exercise "Try again" (#1402):
    // any name starting `flaky-` fails once, then provisions normally.
    failedOnce: new Set(),
    // Jobs whose run ends failed when it finishes (a `tourfail-` founder's
    // sample run, #1406).
    failing: new Set(),
    // The org AI switch (`GET`/`PUT /v1/orgs/{org}/ai-settings`, #1613): empty
    // means every org inherits, as a real org that never chose does.
    aiSettings: {},
    // The model's judgements under a dataset's review policy
    // (`GET …/ai-adjudications`, #1613): two DECISIONS per org, one standing
    // and one already undone, on pairs that are not in the inbox — so the
    // queue's counts and baselines are untouched and the "Decided by AI" tab
    // has both states to show. No `left` judgements: those would put an AI
    // answer beside an inbox pair every other spec asserts on.
    aiAdjudications: Object.fromEntries(
      ["acme-dev", "mutable-dev", "mutable-ios", "mutable-android"].map((org) => [
        org,
        [
          {
            id: "01jmaiadj0000000000000002",
            review_id: "01jmaidec00002",
            rec_a_key: "crm:C-0902",
            rec_b_key: "billing:B-0902",
            match_probability: 0.81,
            outcome: "decided",
            verdict: "match",
            confidence: 0.96,
            reasoning: "The email addresses are identical and the birth dates agree.",
            abstention: null,
            model: "claude-opus-5-5",
            resolution: "match",
            decided_by: "ai:claude-opus-5-5",
            overridden_by: null,
            overridden_at: null,
            run_id: "01jm0000000000000000000002",
            job_id: "01jmaijob00002",
            created_at: "2026-12-04T03:05:00+00:00",
          },
          {
            id: "01jmaiadj0000000000000001",
            review_id: "01jmaidec00001",
            rec_a_key: "crm:C-0901",
            rec_b_key: "webforms:W-0901",
            match_probability: 0.74,
            outcome: "decided",
            verdict: "no_match",
            confidence: 0.93,
            reasoning:
              "Different birth dates and a different street; the shared surname is common.",
            abstention: null,
            model: "claude-opus-5-5",
            resolution: "no_match",
            decided_by: "ai:claude-opus-5-5",
            overridden_by: "user:steward@acme.dev",
            overridden_at: "2026-12-04T09:12:00+00:00",
            run_id: "01jm0000000000000000000001",
            job_id: "01jmaijob00001",
            created_at: "2026-12-03T03:05:00+00:00",
          },
        ],
      ]),
    ),
    mergePreviews: seedMergePreviews(),
    mergeApplies: Object.fromEntries(
      ["acme-dev", "mutable-dev", "mutable-ios", "mutable-android"].map((org) => [
        `${org}:01jmprev00003`,
        { status: "applied", detail: "1 victim(s) merged" },
      ]),
    ),
    mergeRestores: {},
    leadConversions: Object.fromEntries(
      ["acme-dev", "mutable-dev", "mutable-ios", "mutable-android"].map((org) => [
        org,
        [
          {
            id: "01jmconv00001",
            connection_id: "conn-prod",
            entity_id: "ent-cv-1",
            lead_external_id: "00Q000000000001",
            lead_record_key: "sf_leads:00Q000000000001",
            contact_external_id: "003000000000009",
            contact_record_key: "sf_contacts:003000000000009",
            fingerprint: "v1:cv1",
            status: "planned",
            decided_by: null,
            apply_status: null,
            account_id: null,
            apply_detail: null,
            created_at: "2026-11-27T08:00:00Z",
          },
        ],
      ]),
    ),
    upsertPreviews: Object.fromEntries(
      ["acme-dev", "mutable-dev", "mutable-ios", "mutable-android"].map((org) => [
        org,
        [1, 2].map((n) => ({
          id: `01jmups${String(n).padStart(5, "0")}`,
          connection_id: "conn-prod",
          object: "Contact",
          entity_id: `ent-up-${String(n)}`,
          external_id_field: "DupeZero_Id__c",
          external_id_value: `ent-up-${String(n)}`,
          fields: { Email: `new${String(n)}@acme.test`, LastName: `Upload${String(n)}` },
          fingerprint: `v1:up${String(n)}`,
          status: "planned",
          decided_by: null,
          policy_revision: "upol-1",
          apply_status: null,
          sf_record_id: null,
          apply_detail: null,
          created_at: "2026-11-27T08:00:00Z",
        })),
      ]),
    ),
    autoApprovals: {
      "acme-dev": [
        {
          id: "rule-1",
          connection_id: "conn-prod",
          object: "Contact",
          enabled: true,
          min_score: 0.99,
          max_members: 2,
          created_by: "key:admin",
          created_at: "2026-11-27T07:00:00Z",
        },
      ],
    },
    /// Which task a clear started from, per job — so a cleared ledger shows
    /// the cleared suffix pending again rather than silently re-reporting the
    /// old states.
    clearedFrom: {},
    // Watch-org jobs (WATCH_ORGS): job id -> the index of the task it is on,
    // -1 while queued. Kept off the job row, which may carry only the fields
    // the `job` entity declares (tests/unit/mock-fabrication.test.ts).
    advancing: {},
    // Unmerges, keyed `org/entity` (an entity id repeats across fixture orgs):
    // the record keys split off, the splits still waiting on their apply job,
    // and the history events the applied ones wrote.
    unmerged: {},
    entityEvents: {},
    // `org/entity` -> member rows absorbed from entities merged into it, and
    // `org/entity` -> the entity it was merged into (it is retired: a 404).
    absorbed: {},
    mergedInto: {},
    // Apply job id -> what lands when it succeeds (registerApplyJob).
    pendingApplies: {},
    // Per-org dataset rows; `datasetsFor` seeds each org's on first read.
    // Only `datasets-dev` declares its own, because it is the one org with
    // more than the convergence sweep's single `default`.
    datasets: Object.fromEntries(
      ["datasets-dev", "datasets-ios", "datasets-android"].map((name) => [
        name,
        [
          {
            name: "default",
            display_name: null,
            entity_type: "person",
            state: "active",
            active_config_version: 1,
            sample: false,
            created_at: "2026-09-23T12:00:00Z",
            updated_at: "2026-09-23T12:00:00Z",
          },
          {
            name: "accounts",
            display_name: "Accounts — EMEA",
            entity_type: "account",
            state: "active",
            active_config_version: 3,
            sample: false,
            created_at: "2026-09-25T09:30:00Z",
            updated_at: "2026-09-25T09:30:00Z",
          },
        ],
      ]),
    ),
    // `org/dataset` -> polls remaining before a provisioning dataset flips.
    datasetPollsUntilActive: {},
    orgs: {
      "acme-dev": {
        id: "uuid-acme-dev",
        name: "acme-dev",
        state: "active",
        active_config_version: 1,
        drop_root: "/dev/drop/acme-dev",
        created_at: "2026-09-20T12:00:00Z",
        resources: { duckdb_threads: 2, duckdb_memory_limit: "4GB" },
      },
      "mutable-dev": {
        id: "uuid-mutable-dev",
        name: "mutable-dev",
        state: "active",
        active_config_version: 1,
        drop_root: "/dev/drop/mutable-dev",
        created_at: "2026-09-21T12:00:00Z",
        resources: { duckdb_threads: 2, duckdb_memory_limit: "4GB" },
      },
      // The review merge dialog's own org (spec 2.8): its ONE open review is a
      // pair whose rec_a already sits in a two-member entity, so the dialog's
      // group is THREE records — the shape the pair-only grid cannot show.
      // Private to the dialog spec, because a merge resolves the review and
      // no other journey may watch it disappear.
      "merge-dev": {
        id: "uuid-merge-dev",
        name: "merge-dev",
        state: "active",
        active_config_version: 1,
        drop_root: "/dev/drop/merge-dev",
        created_at: "2026-09-21T12:00:00Z",
        resources: { duckdb_threads: 2, duckdb_memory_limit: "4GB" },
      },
      // An account/org-entity tenant: the read API serves company_name/domain,
      // and the UI (wizard canonical attributes, duplicates preview, display
      // names) switches to the account vocabulary off its `entity_type: account`
      // config. Never pixel-compared.
      "orgs-dev": {
        id: "uuid-orgs-dev",
        name: "orgs-dev",
        state: "active",
        active_config_version: 1,
        drop_root: "/dev/drop/orgs-dev",
        created_at: "2026-09-22T12:00:00Z",
        resources: { duckdb_threads: 2, duckdb_memory_limit: "4GB" },
      },
      // The multi-dataset tenants: the only fixture orgs with more than one,
      // so the switcher, the manage table and the org-home dispatcher have a
      // real choice to make. One per device project, like every other
      // mutating journey — creating and suspending datasets here would
      // otherwise race across the three projects sharing this server. Their
      // datasets are declared below rather than seeded from the org.
      ...Object.fromEntries(
        ["datasets-dev", "datasets-ios", "datasets-android"].map((name) => [
          name,
          {
            id: `uuid-${name}`,
            name,
            state: "active",
            active_config_version: 1,
            drop_root: `/dev/drop/${name}`,
            created_at: "2026-09-23T12:00:00Z",
            resources: { duckdb_threads: 2, duckdb_memory_limit: "4GB" },
          },
        ]),
      ),
    },
    pollsUntilActive: {},
    metrics: {
      "acme-dev": {
        records: 800,
        entities: 512,
        duplicate_groups: 118,
        records_in_duplicate_groups: 406,
        open_reviews: 14,
        snapshot: 42,
      },
      "mutable-dev": {
        records: 10,
        entities: 10,
        duplicate_groups: 0,
        records_in_duplicate_groups: 0,
        open_reviews: 3,
        snapshot: 3,
      },
      "merge-dev": {
        records: 12,
        entities: 10,
        duplicate_groups: 1,
        records_in_duplicate_groups: 2,
        open_reviews: 3,
        snapshot: 4,
      },
      "orgs-dev": {
        records: 44,
        entities: 24,
        duplicate_groups: 8,
        records_in_duplicate_groups: 16,
        open_reviews: 0,
        snapshot: 12,
      },
    },
    golden: {
      "acme-dev": Array.from({ length: 230 }, (_, index) => goldenRecord(index)),
      "mutable-dev": [],
      // Two entities the manual-merge spec selects on merge-dev's records
      // screen: posting the merge bumps this org's stagedCount, which is why
      // the journey cannot run on acme-dev (whose banner count is asserted).
      "merge-dev": [goldenRecord(0), goldenRecord(1)],
      "orgs-dev": Array.from({ length: 24 }, (_, index) => accountGoldenRecord(index)),
    },
    runs: {
      "acme-dev": [
        {
          id: "01jm0000000000000000000002",
          mode: "incremental",
          status: "succeeded",
          started_at: "2026-09-24T06:00:04Z",
          ended_at: "2026-09-24T06:01:16Z",
          model_version: "mv-2026-09-23",
          rebuild_reason: null,
          auto_merged_pairs: 12,
        },
        {
          id: "01jm0000000000000000000001",
          mode: "full",
          status: "succeeded",
          started_at: "2026-09-23T06:00:02Z",
          ended_at: "2026-09-23T06:03:41Z",
          model_version: "mv-2026-09-23",
          rebuild_reason: "initial",
          auto_merged_pairs: 148,
        },
      ],
    },
    jobs: {
      "acme-dev": [
        {
          id: "01jm000000000000000000000c",
          org_id: "acme-dev",
          kind: "run_all_incremental",
          params: {},
          state: "running",
          priority: 0,
          idempotency_key: "manual-1",
          run_id: "01jm0000000000000000000003",
          attempt: 1,
          max_attempts: 3,
          error_class: null,
          error_detail: null,
        },
        {
          id: "01jm000000000000000000000b",
          org_id: "acme-dev",
          kind: "run_all_incremental",
          params: {},
          state: "failed",
          priority: 0,
          idempotency_key: "sched:nightly:2026-09-25T06:00:00Z",
          run_id: null,
          attempt: 3,
          max_attempts: 3,
          error_class: "transient_io",
          error_detail: "S3 connection reset during assemble",
        },
        {
          id: "01jm000000000000000000000a",
          org_id: "acme-dev",
          kind: "train",
          params: {},
          state: "succeeded",
          priority: 0,
          idempotency_key: "bootstrap-train",
          run_id: null,
          attempt: 1,
          max_attempts: 3,
          error_class: null,
          error_detail: null,
        },
      ],
      // Only tests that mutate job state touch this org, so acme-dev's fixtures
      // stay byte-stable for the visual baselines under parallel projects.
      "merge-dev": [],
      "mutable-dev": [
        {
          id: "01jmmutable00000000000000m1",
          org_id: "mutable-dev",
          kind: "run_all_incremental",
          params: {},
          state: "running",
          priority: 0,
          idempotency_key: "mutable-1",
          run_id: null,
          attempt: 1,
          max_attempts: 3,
          error_class: null,
          error_detail: null,
        },
        {
          id: "01jmmutable00000000000000m2",
          org_id: "mutable-dev",
          kind: "run_all_full",
          params: {},
          state: "failed",
          priority: 0,
          idempotency_key: "mutable-2",
          run_id: null,
          attempt: 3,
          max_attempts: 3,
          error_class: "transient_io",
          error_detail: "disk full",
        },
      ],
    },
    reviews: {
      "acme-dev": Array.from({ length: 14 }, (_, index) => ({
        id: `01jmrev${String(index + 1).padStart(5, "0")}`,
        subject_type: "pair",
        rec_a_key: `crm:C-${String(1000 + index)}`,
        rec_b_key: `webforms:W-${String(2000 + index)}`,
        entity_id: null,
        reason: index === 13 ? "never_unsatisfiable" : "gray_band",
        // A `never_unsatisfiable` escalation has NO probability: the engine
        // writes `CAST(NULL AS double)` because it is a structural
        // contradiction, not a scored pair. The mock gave it one, which would
        // have made a confidence band appear to include it — the mock
        // encoding a belief about the server rather than its behaviour.
        // Spread across the whole gray band (0.62 to 0.92) rather than bunched
        // in 0.82-0.88: a fixture whose rows all sit in ONE band cannot
        // distinguish a working confidence filter from an ignored one, which is
        // the same trap the entity-event detail test fell into.
        match_probability: index === 13 ? null : 0.62 + index * 0.025,
        waterfall: {
          gamma_email: 2,
          mw_email: 4.1,
          gamma_family_name: 2,
          mw_family_name: 1.8,
          mw_tf_adj_family_name: 0.4,
          gamma_birth_date: 0,
          mw_birth_date: -2.3,
          match_weight: 4.0,
        },
        status: "open",
        first_seen_run_id: "01jm0000000000000000000002",
        last_seen_run_id: "01jm0000000000000000000002",
        resolved_by: null,
        resolved_at: null,
      })),
      // Enough rows for three parallel device projects to each triage 20
      // without touching acme-dev (whose counts are pixel- and text-asserted).
      // crm:G-1 is already one of TWO members of its entity (the merge-group
      // read adds archive:G-1), so deciding this pair merges THREE records.
      // THREE copies of the same pair: merging resolves the review, and the
      // spec holds three tests — one review each, or the later tests face an
      // empty inbox.
      "merge-dev": ["01", "02", "03"].map((suffix) => ({
        id: `01jmmergerev000000000000${suffix}`,
        subject_type: "pair",
        rec_a_key: "crm:G-1",
        rec_b_key: "billing:G-9",
        entity_id: null,
        reason: "gray_band",
        match_probability: 0.87,
        waterfall: {
          gamma_email: 1,
          mw_email: 1.4,
          gamma_family_name: 2,
          mw_family_name: 2.2,
          match_weight: 3.6,
        },
        status: "open",
        first_seen_run_id: "01jm0000000000000000000002",
        last_seen_run_id: "01jm0000000000000000000002",
        resolved_by: null,
        resolved_at: null,
      })),
      "mutable-dev": Array.from({ length: 120 }, (_, index) => ({
        id: `01jmmutrev${String(index + 1).padStart(4, "0")}`,
        subject_type: "pair",
        rec_a_key: `crm:M-${String(index)}`,
        rec_b_key: `billing:B-${String(index)}`,
        entity_id: null,
        reason: "gray_band",
        match_probability: 0.7 + index * 0.01,
        waterfall: { gamma_email: 1, mw_email: 1.2, mw_birth_date: -0.4, match_weight: 0.8 },
        status: "open",
        first_seen_run_id: "01jm0000000000000000000002",
        last_seen_run_id: "01jm0000000000000000000002",
        resolved_by: null,
        resolved_at: null,
      })),
    },
    stagedCount: { "acme-dev": 3, "mutable-dev": 0, "merge-dev": 0 },
    assertions: {
      "acme-dev": [
        {
          assertion_id: "01jmassert0000000000000003",
          rec_a_key: "crm:C-1000",
          rec_b_key: "webforms:W-2000",
          kind: "never",
          active: true,
          created_by: "user:steward@acme.dev via key:mock",
          created_at: "2026-09-25T10:00:00Z",
          retracted_by: null,
          retracted_at: null,
          note: "unmerge:01jm0e000000",
        },
        {
          assertion_id: "01jmassert0000000000000002",
          rec_a_key: "crm:C-1005",
          rec_b_key: "billing:B-3001",
          kind: "always",
          active: true,
          created_by: "user:admin@acme.dev via key:mock",
          created_at: "2026-09-24T09:00:00Z",
          retracted_by: null,
          retracted_at: null,
          note: "confirmed same person by phone",
        },
        {
          assertion_id: "01jmassert0000000000000001",
          rec_a_key: "crm:C-1009",
          rec_b_key: "webforms:W-2009",
          kind: "always",
          active: false,
          created_by: "user:steward@acme.dev via key:mock",
          created_at: "2026-09-23T09:00:00Z",
          retracted_by: "user:admin@acme.dev via key:mock",
          retracted_at: "2026-09-24T11:00:00Z",
          note: null,
        },
      ],
      "mutable-dev": [],
      "merge-dev": [],
    },
    contradictions: {
      "acme-dev": [
        {
          rec_a_key: "crm:C-1005",
          rec_b_key: "webforms:W-2005",
          never_assertion_id: "01jmassert0000000000000003",
          always_assertion_ids: ["01jmassert0000000000000002"],
          component: ["crm:C-1005", "billing:B-3001", "webforms:W-2005"],
        },
      ],
      "mutable-dev": [],
      "merge-dev": [],
    },
    matchScores: {
      "acme-dev": Array.from({ length: 30 }, (_, index) => ({
        rec_a_key: `crm:C-${String(5000 + index)}`,
        rec_b_key: `webforms:W-${String(9000 + index)}`,
        match_probability: 0.95 + (index % 5) * 0.01,
        model_version: "mv-2026-09-23",
        evidence: { gamma_email: 2, mw_email: 4.1, match_weight: 5.2 },
        run_id: "01jm0000000000000000000002",
        scored_at: "2026-09-24T06:01:00Z",
      })),
      "mutable-dev": [],
      "merge-dev": [],
    },
    // The tag vocabulary and its applications. Retiring is a SOFT delete
    // upstream, so a retired tag keeps its taggings and simply stops being
    // offered — mirrored here, or a spec would not see the real behaviour.
    tags: {
      // Seeded and already applied, so a READ-ONLY spec has chips to read
      // without creating any. The viewer spec needs this org specifically: the
      // erweb fixtures grant a viewer membership only in `acme-dev`, and the
      // per-project orgs get admin and steward alone — a viewer there gets a
      // 404 from the tenant layout rather than a readonly page.
      "acme-dev": [
        {
          id: "01jmtagseed0000000000000001",
          org_id: "uuid-acme-dev",
          name: "watchlist",
          description: "Kept an eye on",
          kind: "user",
          apply_min_role: null,
          active: true,
          created_by: "steward@acme.dev",
          created_at: "2026-09-24T07:00:00Z",
          updated_at: "2026-09-24T07:00:00Z",
        },
      ],
    },
    taggings: {
      "acme-dev": [
        {
          id: "01jmtaggingseed00000000001",
          org_id: "uuid-acme-dev",
          tag_id: "01jmtagseed0000000000000001",
          subject_type: "entity",
          subject_id: "01jm0e000000",
          created_by: "steward@acme.dev",
          created_at: "2026-09-24T07:00:00Z",
          updated_at: "2026-09-24T07:00:00Z",
        },
      ],
    },
    // Verdicts a human has recorded. Keyed by org and seeded empty: the
    // labelling queue excludes pairs that appear here, mirroring the server, so
    // a spec that records one and re-reads the queue sees it gone.
    labels: {
      "acme-dev": [],
    },
    // The model registry. Two names ACTIVE at once, because activation is
    // unique per (org, name) — the shape an ensemble has, and the shape the
    // page's `active` list has to render.
    models: {
      "acme-dev": [
        {
          id: "01jmmodel00000000000000001",
          name: "default",
          version: 1,
          entity_type: "person",
          model_hash: "f9051b00384be3eff7790b690c842b9c19b40081f91203b2c11c9b364ab12c8d",
          model_version_label: "v0001",
          comparator_algorithm_version: 1,
          tf_snapshot_id: "01JWMDTFSNAP00000000000001",
          state: "active",
          provenance: { origin: "seeded" },
          created_by: "key:01jmkey0000000000000000001",
          activated_at: "2026-09-20T10:00:00Z",
          created_at: "2026-09-20T10:00:00Z",
        },
        {
          id: "01jmmodel00000000000000002",
          name: "default",
          version: 2,
          entity_type: "person",
          model_hash: "aa11bb22cc33dd44ee55ff6677889900aabbccddeeff00112233445566778899",
          model_version_label: "v0002",
          comparator_algorithm_version: 1,
          tf_snapshot_id: "01JWMDTFSNAP00000000000002",
          state: "draft",
          provenance: { origin: "uploaded", by: "admin@acme.dev" },
          created_by: "user:admin@acme.dev",
          activated_at: null,
          created_at: "2026-09-24T09:30:00Z",
        },
        {
          id: "01jmmodel00000000000000003",
          name: "strict",
          version: 1,
          entity_type: "person",
          model_hash: "bb22cc33dd44ee55ff6677889900aabbccddeeff001122334455667788990011",
          model_version_label: "v0001-strict",
          comparator_algorithm_version: 1,
          tf_snapshot_id: "01JWMDTFSNAP00000000000003",
          state: "active",
          provenance: { origin: "compiled" },
          created_by: "user:admin@acme.dev",
          activated_at: "2026-09-25T11:00:00Z",
          created_at: "2026-09-25T11:00:00Z",
        },
      ],
    },
    // E11b: links are created and removed by the spec, so this is mutable and
    // keyed by org — one org per device project, for the reason tags and
    // webhooks each got one.
    entityLinks: {},
    receipts: {
      "acme-dev": [
        {
          id: "01jmbatch000000000000000003",
          run_id: "01jm0000000000000000000002",
          source_system: "webforms",
          path: "/drop/webforms.csv",
          new_count: 12,
          changed_count: 3,
          unchanged_count: 240,
          tombstone_count: 1,
          resurrected_count: 0,
          full_refresh_keys: false,
          matched_count: 9,
          review_count: 2,
          unmatched_count: 4,
          screened_at: "2026-09-24T06:00:30Z",
          created_at: "2026-09-24T06:00:10Z",
        },
        {
          id: "01jmbatch000000000000000002",
          run_id: "01jm0000000000000000000001",
          source_system: "crm",
          path: "/drop/crm.csv",
          new_count: 0,
          changed_count: 0,
          unchanged_count: 300,
          tombstone_count: 0,
          resurrected_count: 0,
          full_refresh_keys: false,
          // Deliberately UNSCREENED: the run that landed this delivery scored
          // nothing, so the panel must show an em dash rather than a 0. Left
          // null so that path is exercised instead of assumed.
          matched_count: null,
          review_count: null,
          unmatched_count: null,
          screened_at: null,
          created_at: "2026-09-23T06:00:08Z",
        },
      ],
      "mutable-dev": [],
      "merge-dev": [],
    },
    schedules: {
      "acme-dev": [
        {
          id: "01jmsched00000000000000001",
          kind: "run_all_incremental",
          cron: "0 6 * * *",
          enabled: true,
          source: "api",
          last_enqueued_at: "2026-09-24T06:00:00Z",
          params: {},
        },
        {
          id: "01jmsched00000000000000002",
          kind: "correct",
          cron: "0 3 * * 0",
          enabled: true,
          source: "config:correction_pass",
          last_enqueued_at: null,
          params: {},
        },
        // The cadence of acme-dev's Salesforce source binding (#1605): a
        // binding on a cron owns one `extract` schedule, `source: binding`.
        {
          id: "01jmsched00000000000000009",
          kind: "extract",
          cron: "15 * * * *",
          enabled: true,
          source: "binding",
          last_enqueued_at: "2026-09-24T06:15:00Z",
          params: {
            connection_id: "01jmconn000000000000000001",
            object: "Contact",
            source: "crm",
            mode: "incremental",
          },
        },
      ],
      "mutable-dev": [],
      "merge-dev": [],
    },
    // Connections (#1604), as `ConnectionItem` rows: every provider, never a
    // credential (er-server stores a Salesforce secret and returns it from no
    // endpoint; an S3 connection holds none). The Salesforce fields
    // (`instance_url`, `auth_kind`, `api_version`) stay at the top level, where
    // the pre-#1604 listing served them, and are null for S3 — as on the
    // server. Org-scoped: one connection feeds any dataset. Only the orgs the
    // Schedules, Connections and Pipeline specs read are seeded; every other
    // org has none, which is a state each surface has to render too.
    connections: {
      "acme-dev": [
        sfConnection("01jmconn000000000000000001", "Acme production", "acme.my.salesforce.com", {
          last_checked_at: "2026-09-24T05:00:00Z",
          last_check_ok: true,
          last_check_detail:
            "obtained a client-credentials token from https://acme.my.salesforce.com",
        }),
        s3Connection("01jmconn000000000000000004", "acme-drops", {
          display_name: "Acme drop bucket",
          last_checked_at: "2026-09-24T05:05:00Z",
          last_check_ok: false,
          last_check_detail:
            "could not list s3://acme-tenant-drops/tenants/acme as arn:aws:iam::123456789012:role/er-ingest: AccessDenied",
        }),
        // The operator's S3 ingest configuration, converged into a connection
        // by the dispatcher (#1606): this system's own identity, ingress only,
        // named and labelled as `converge_operator_s3` names it.
        s3Connection("01jmconn000000000000000006", "s3-ingest", {
          display_name: "S3 ingest (operator)",
          directions: ["ingress"],
          settings: {
            bucket: "acme-tenant-drops",
            prefix: "tenants/acme",
            region: "us-east-1",
            identity: "host",
          },
        }),
      ],
      "mutable-dev": [
        sfConnection("01jmconn000000000000000002", "Acme production", "acme.my.salesforce.com"),
        sfConnection(
          "01jmconn000000000000000003",
          "Acme sandbox",
          "acme--uat.sandbox.my.salesforce.com",
        ),
        // An S3 connection beside the two Salesforce ones: the Schedules
        // screen's pull picker must leave it out (a pull reads Salesforce).
        s3Connection("01jmconn000000000000000005", "mutable-drops"),
      ],
    },
    // Dataset bindings (#1605), as `BindingItem` rows, keyed by org (every
    // fixture org has one dataset, `default`). acme-dev, the pixel-compared
    // org, pulls `crm` from Salesforce hourly and names one file destination;
    // `billing` and `webforms` are bound to nothing — fed by upload or API.
    bindings: {
      "acme-dev": [
        {
          id: "01jmbind000000000000000001",
          dataset: "default",
          connection_id: "01jmconn000000000000000001",
          provider: "salesforce",
          direction: "ingress",
          source: "crm",
          read: { object: "Contact", mode: "incremental" },
          cadence: "15 * * * *",
          schedule_id: "01jmsched00000000000000009",
          result_kinds: null,
          format: null,
          trigger: null,
          path_template: null,
          created_at: "2026-09-22T09:00:00Z",
        },
        // The converge's `continuous` binding for a source the operator's
        // prefix feeds (#1606): polled on every dispatcher tick.
        {
          id: "01jmbind000000000000000003",
          dataset: "default",
          connection_id: "01jmconn000000000000000006",
          provider: "s3",
          direction: "ingress",
          source: "webforms",
          read: { key_pattern: "{source}/*.csv" },
          cadence: "continuous",
          schedule_id: null,
          result_kinds: null,
          format: null,
          trigger: null,
          path_template: null,
          created_at: "2026-09-22T09:02:00Z",
        },
        {
          id: "01jmbind000000000000000002",
          dataset: "default",
          connection_id: "01jmconn000000000000000004",
          provider: "s3",
          direction: "egress",
          source: null,
          read: null,
          cadence: null,
          schedule_id: null,
          result_kinds: ["golden", "duplicates"],
          format: "parquet",
          trigger: "after_run",
          path_template: "{dataset}/{run_id}/{kind}.{format}",
          created_at: "2026-09-22T09:05:00Z",
        },
      ],
    },
    // Result delivery journals (#1607), as `result_deliveries` rows keyed by
    // org. acme-dev's destination delivered run ...01 and was refused on run
    // ...02: its bucket's role stopped trusting this system, which is what
    // the connection's own failed check (AccessDenied) already says, and what
    // every real cross-account delivery reads as until #1662.
    resultDeliveries: {
      "acme-dev": [
        journalRow(ACME_DESTINATION, "01jm0000000000000000000002", "golden", {
          state: "failed",
          attempts: 1,
          job_id: "01jmdeliverjob000000000002",
          error_class: "access",
          error_detail: ACCESS_DENIED,
          created_at: "2026-09-24T06:04:00Z",
          updated_at: "2026-09-24T06:04:05Z",
        }),
        journalRow(ACME_DESTINATION, "01jm0000000000000000000002", "duplicates", {
          state: "failed",
          attempts: 1,
          job_id: "01jmdeliverjob000000000002",
          error_class: "access",
          error_detail: ACCESS_DENIED,
          created_at: "2026-09-24T06:04:00Z",
          updated_at: "2026-09-24T06:04:05Z",
        }),
        journalRow(ACME_DESTINATION, "01jm0000000000000000000001", "golden", {
          state: "sent",
          attempts: 1,
          job_id: "01jmdeliverjob000000000001",
          manifest_key: `tenants/acme/default/01jm0000000000000000000001/golden.parquet.manifest.json`,
          rows: 1204,
          bytes: 88412,
          sha256: "9f2c4e1b7a63d05e8c41f2a9b6d3e7c05a18f4b2c9d6e3a70b15c8f2e4d9a6b1",
          sent_at: "2026-09-23T06:04:09Z",
          created_at: "2026-09-23T06:04:00Z",
          updated_at: "2026-09-23T06:04:09Z",
        }),
        journalRow(ACME_DESTINATION, "01jm0000000000000000000001", "duplicates", {
          state: "sent",
          attempts: 1,
          job_id: "01jmdeliverjob000000000001",
          manifest_key: `tenants/acme/default/01jm0000000000000000000001/duplicates.parquet.manifest.json`,
          rows: 310,
          bytes: 19877,
          sha256: "4b8e2d6a1c9f3e7b05d4a2c8e6f1b3d9a7c5e2f0b4d8a6c1e3f9b7d5a2c4e6f8",
          sent_at: "2026-09-23T06:04:11Z",
          created_at: "2026-09-23T06:04:00Z",
          updated_at: "2026-09-23T06:04:11Z",
        }),
      ],
    },
    // Subscriptions and the delivery log. `events` is an array of catalogued
    // names, exactly as the webhook entity's jsonb column stores it.
    // API keys per org, as `ApiKeyWire` rows: no `key_hash`, no plaintext.
    // The plaintext lives only in the POST response, exactly as on er-server.
    apiKeys: {},
    webhooks: {
      "acme-dev": [
        {
          id: "01jmwh00000000000000000001",
          url: "https://hooks.example.com/er/acme",
          events: ["job.succeeded", "job.failed", "entity.merged"],
          active: true,
        },
      ],
      "mutable-dev": [],
      "merge-dev": [],
    },
    deliveries: {
      "acme-dev": [
        {
          id: "01jmwhd0000000000000000001",
          webhook_id: "01jmwh00000000000000000001",
          event_type: "job.succeeded",
          payload: {
            event: "job.succeeded",
            org: "acme-dev",
            job_id: "01jm0000000000000000000002",
            kind: "run_all_full",
            state: "succeeded",
          },
          state: "delivered",
          attempt: 1,
          max_attempts: 6,
          next_attempt_at: null,
          response_code: 200,
          error: null,
          delivered_at: "2026-09-24T06:00:02Z",
          created_at: "2026-09-24T06:00:01Z",
        },
        {
          id: "01jmwhd0000000000000000002",
          webhook_id: "01jmwh00000000000000000001",
          event_type: "entity.merged",
          payload: {
            event: "entity.merged",
            org: "acme-dev",
            run_id: "01jm0000000000000000000002",
            job_id: "01jm0000000000000000000002",
            event_type: "merged",
            count: 3,
            detail_path:
              "/v1/orgs/acme-dev/runs/01jm0000000000000000000002/entity-events?event_type=merged",
          },
          state: "failed",
          attempt: 6,
          max_attempts: 6,
          next_attempt_at: null,
          response_code: 500,
          error: "subscriber returned 500",
          delivered_at: null,
          created_at: "2026-09-24T06:00:03Z",
        },
        {
          id: "01jmwhd0000000000000000003",
          webhook_id: "01jmwh00000000000000000001",
          event_type: "job.failed",
          payload: {
            event: "job.failed",
            org: "acme-dev",
            job_id: "01jm0000000000000000000009",
            kind: "train",
            state: "failed",
          },
          state: "pending",
          attempt: 2,
          max_attempts: 6,
          next_attempt_at: "2026-09-24T06:02:00Z",
          response_code: null,
          error: "connection refused",
          delivered_at: null,
          created_at: "2026-09-24T06:01:00Z",
        },
      ],
      "mutable-dev": [],
      "merge-dev": [],
    },
    // Retained metric snapshots, NEWEST FIRST — the order `metric_snapshot/read/
    // recent` pages in. The rates are DERIVED on read by the server, so they
    // are sent here too; a null rate is what an empty corpus produces and is
    // deliberately present in the series so the gap branch is exercised.
    insights: {
      "acme-dev": [
        {
          run_id: "01jm0000000000000000000003",
          captured_at: "2026-09-24T06:05:00Z",
          records: 13,
          entities: 10,
          duplicate_records: 6,
          duplicate_groups: 3,
          largest_group: 4,
          review_backlog: 40,
          auto_merge_pairs: 5,
          review_band_pairs: 40,
          duplicate_rate: 0.4615,
          records_per_entity: 1.3,
        },
        {
          run_id: "01jm0000000000000000000002",
          captured_at: "2026-09-23T06:05:00Z",
          records: 11,
          entities: 9,
          duplicate_records: 4,
          duplicate_groups: 2,
          largest_group: 3,
          review_backlog: 36,
          auto_merge_pairs: 3,
          review_band_pairs: 36,
          duplicate_rate: 0.3636,
          records_per_entity: 1.22,
        },
        {
          run_id: "01jm0000000000000000000001",
          captured_at: "2026-09-22T06:05:00Z",
          records: 0,
          entities: 0,
          duplicate_records: 0,
          duplicate_groups: 0,
          largest_group: 0,
          review_backlog: 0,
          auto_merge_pairs: 0,
          review_band_pairs: 0,
          duplicate_rate: null,
          records_per_entity: null,
        },
      ],
      "mutable-dev": [],
      "merge-dev": [],
    },
    configs: {
      "acme-dev": {
        version: 1,
        yaml: [
          "tenant: acme",
          "thresholds:",
          "  auto_merge: 0.95",
          "  review_low: 0.60",
          "blocking:",
          '  - { key_type: email_exact, expr: "email" }',
          '  - { key_type: phone_exact, expr: "phone_e164" }',
          "comparisons:",
          "  email: { levels: [exact, username_exact, null], tf: true }",
          "  family_name: { levels: [exact, null], tf: true }",
          "survivorship:",
          "  email: [validated, source_priority, recency]",
          "  given_name: [source_priority, frequency, completeness]",
          "sources:",
          "  crm:",
          "    priority_rank: 1",
          "  billing:",
          "    priority_rank: 2",
          "  webforms:",
          "    priority_rank: 3",
        ].join("\n"),
        config_hash: "mockhash",
        state: "published",
        tier: null,
        created_by: "operator",
        created_at: "2026-09-20T12:00:00Z",
        published_at: "2026-09-20T12:00:00Z",
      },
      "merge-dev": {
        version: 1,
        yaml: "tenant: merge\nthresholds:\n  auto_merge: 0.95\n  review_low: 0.60\nsurvivorship:\n  email: [validated, recency]\nsources:\n  crm:\n    priority_rank: 1",
        created_by: "operator",
        created_at: "2026-09-20T12:00:00Z",
        published_at: "2026-09-20T12:00:00Z",
      },
      "mutable-dev": {
        version: 1,
        yaml: "tenant: mutable\nthresholds:\n  auto_merge: 0.95\n  review_low: 0.60\nsurvivorship:\n  email: [validated, recency]\nsources:\n  crm:\n    priority_rank: 1",
        config_hash: "mockhash2",
        state: "published",
        tier: null,
        created_by: "operator",
        created_at: "2026-09-21T12:00:00Z",
        published_at: "2026-09-21T12:00:00Z",
      },
      "orgs-dev": {
        version: 1,
        yaml: [
          "tenant: account",
          "entity_type: account",
          "thresholds:",
          "  auto_merge: 0.95",
          "  review_low: 0.60",
          "survivorship:",
          "  company_name: [source_priority, frequency, completeness]",
          "sources:",
          "  crm:",
          "    priority_rank: 1",
          "  vendors:",
          "    priority_rank: 2",
        ].join("\n"),
        config_hash: "mockhash-acct",
        state: "published",
        tier: null,
        created_by: "operator",
        created_at: "2026-09-22T12:00:00Z",
        published_at: "2026-09-22T12:00:00Z",
      },
    },
  };

  // One private triage org per mobile device project, cloned from the
  // mutable-dev pattern, so parallel projects never race a shared queue. The
  // wizard-* orgs isolate the activate-and-run journey, whose publish flips
  // the active config's sources block.
  for (const org of [
    "mutable-ios",
    "mutable-android",
    "fresh-dev",
    "wizard-dev",
    "wizard-ios",
    "wizard-android",
    // The draft-only workspace keeps its published version through parallel saves.
    "source-drafts-dev",
    "source-upload-dev",
    "replacement-dev",
    "replacement-ios",
    "replacement-android",
    "selectall-dev",
    // Scoping a run to a segment starts one, which takes the org's single
    // writer slot — it cannot share with the Runs page's Run-now test.
    "segment-dev",
    // Drafting a config from a description APPENDS a version, so it cannot
    // share an org with the publish journeys that assert "v2 published" and
    // click `diff-2` — an extra draft shifts both. Desktop-only, so one org.
    "configai-dev",
    // Activating a version ARCHIVES the one it replaces, so the registry gets
    // one org per device project: all three share this server, and a project
    // that activates would otherwise flip the state another is asserting.
    "models-dev",
    "models-ios",
    "models-android",
    // Subscribing and removing both mutate the list, so the webhook page gets
    // one org per device project for the same reason the registry does.
    "webhooks-dev",
    "webhooks-ios",
    "webhooks-android",
    // Minting and revoking both mutate the key list, so the API-keys page gets
    // one org per device project for the same reason the webhook page does.
    "keys-dev",
    "keys-ios",
    "keys-android",
    // Creating a tag changes the vocabulary every other test on that org is
    // offered, so tagging gets one org per device project too.
    "tags-dev",
    "tags-ios",
    "tags-android",
    // Recording a verdict REMOVES the pair from the queue (the server excludes
    // already-labelled pairs), so labelling gets one org per device project
    // for the same reason the registry and the webhook page do.
    "labeling-dev",
    "labeling-ios",
    "labeling-android",
    // Starting a run takes the org's one writer slot; sharing an org with the
    // Runs page's Run-now test would disable whichever button ran second.
    "palette-dev",
    // The run rail's orgs (#1345): a job started in one advances one task per
    // poll of its ledger (`WATCH_ORGS`), one org per device project.
    "watch-dev",
    "watch-ios",
    "watch-android",
    // The first results (#1350): fresh tenants whose first run is still to
    // come, and one whose first run already landed. Re-seeded below.
    ...FIRST_RUN_ORGS,
    "firstdone-dev",
    // The run morph (#1351): a run started here stays queued, so it is still
    // active when the journey opens it, and no other spec's run is the one
    // the runs page or the dashboard shows. One per device project.
    "morph-dev",
    "morph-ios",
    "morph-android",
    // The Connections page (#1608): registering, testing and retiring all
    // mutate the org's list, so one org per device project.
    "connections-dev",
    "connections-ios",
    "connections-android",
    // The Pipeline (#1608): attaching and removing bindings mutates the
    // dataset's pipeline, so one org per device project. Re-seeded below
    // with two mapped sources and three connections.
    "pipeline-dev",
    "pipeline-ios",
    "pipeline-android",
  ]) {
    state.orgs[org] = {
      id: `uuid-${org}`,
      name: org,
      state: "active",
      active_config_version: 1,
      drop_root: `/dev/drop/${org}`,
      created_at: "2026-09-21T12:00:00Z",
    };
    state.metrics[org] = {
      records: 10,
      entities: 10,
      duplicate_groups: 0,
      records_in_duplicate_groups: 0,
      open_reviews: 40,
      snapshot: 3,
    };
    // A single entity, so a surface rendered ON an entity (the tag chips) has
    // something to render against. Empty golden is right for the orgs whose
    // specs never open one; it is not right for these.
    // THREE entities, not one: `fullyParallel` runs the tests in a file at the
    // same time, so a spec that tags an entity needs its own or it races a
    // sibling removing the tag it just applied. One per test in tags.spec.ts.
    state.golden[org] = [goldenRecord(0), goldenRecord(1), goldenRecord(2)];
    state.runs[org] = [];
    state.jobs[org] = [];
    state.reviews[org] = Array.from({ length: 40 }, (_, index) => ({
      id: `01jm${org.slice(-3)}rev${String(index + 1).padStart(4, "0")}`,
      subject_type: "pair",
      rec_a_key: `crm:M-${String(index)}`,
      rec_b_key: `billing:B-${String(index)}`,
      entity_id: null,
      reason: "gray_band",
      match_probability: 0.7 + index * 0.005,
      waterfall: { gamma_email: 1, mw_email: 1.2, mw_birth_date: -0.4, match_weight: 0.8 },
      status: "open",
      first_seen_run_id: "01jm0000000000000000000002",
      last_seen_run_id: "01jm0000000000000000000002",
      resolved_by: null,
      resolved_at: null,
    }));
    state.stagedCount[org] = 0;
    state.assertions[org] = [];
    state.contradictions[org] = [];
    state.matchScores[org] = [];
    state.labels[org] = [];
    state.tags[org] = [];
    state.taggings[org] = [];
    // A registry of its own, structurally identical to acme-dev's: two names
    // active plus a draft, so each project can activate without racing.
    state.models[org] = state.models["acme-dev"].map((m) => ({
      ...m,
      id: `${m.id.slice(0, 18)}${org.slice(-3)}${m.version}`,
      provenance: { ...m.provenance },
    }));
    state.receipts[org] = [];
    state.insights[org] = state.insights["acme-dev"].map((s) => ({ ...s }));
    // Nine entities in a watch org, not three: every third one has two
    // records, and a journey that splits one mutates it for good, so a retried
    // attempt takes the next (0, 3, 6).
    if (WATCH_ORGS.has(org)) {
      state.golden[org] = Array.from({ length: 9 }, (_, index) => goldenRecord(index));
    }
    // Each watch org holds one finished run at a fixed id: the run page at
    // rest after a success, which is what the finished-run baseline shows. A
    // finished job is not in flight, so Run-now stays live for the rail's own
    // journey.
    if (WATCH_ORGS.has(org)) {
      state.jobs[org] = [
        {
          id: WATCH_DONE_JOB,
          org_id: org,
          kind: "run_all_full",
          params: {},
          state: "succeeded",
          priority: 0,
          idempotency_key: "manual-watch-done",
          run_id: WATCH_DONE_JOB,
          attempt: 1,
          max_attempts: 3,
          error_class: null,
          error_detail: null,
        },
      ];
    }
    state.schedules[org] = [];
    // The webhook page's own orgs start seeded, so the list and the log have
    // something to render before the spec creates anything; every other org
    // starts empty, which is also a state worth rendering.
    // The API-keys page's own orgs start with one active key, so the list has
    // a row to render before the spec mints anything.
    // The three service keys the fixtures record in org_credentials
    // (`mock-<org>-<role>`), as er-server would list them, plus one customer
    // key, so the page renders both kinds before the spec mints anything.
    const keyRow = (id, role, at) => ({
      id,
      org_id: `uuid-${org}`,
      role,
      created_at: at,
      revoked_at: null,
      updated_at: at,
    });
    state.apiKeys[org] = org.startsWith("keys-")
      ? [
          ...["viewer", "steward", "admin"].map((role) =>
            keyRow(`mock-${org}-${role}`, role, "2026-10-01T09:00:00Z"),
          ),
          keyRow(`01jmkey${org.slice(-3)}seed0000000000`, "steward", "2026-11-01T09:00:00Z"),
        ]
      : [];
    const seedWebhooks = org.startsWith("webhooks-");
    state.webhooks[org] = seedWebhooks
      ? state.webhooks["acme-dev"].map((w) => ({ ...w, events: [...w.events] }))
      : [];
    state.deliveries[org] = seedWebhooks
      ? state.deliveries["acme-dev"].map((d) => ({ ...d, payload: { ...d.payload, org } }))
      : [];
    state.configs[org] = {
      version: 1,
      // `columns:` is present because that is the shape a REAL config has
      // (`er-cli/tests/fixtures/test.yaml`) and the shape V8b's
      // `mappedAttributes` reads. Without it this fixture claimed a tenant
      // whose sources map nothing, which is a state the wizard cannot produce.
      yaml: "tenant: mutable\nthresholds:\n  auto_merge: 0.95\n  review_low: 0.60\nsurvivorship:\n  email: [validated, recency]\nsources:\n  crm:\n    priority_rank: 1\n    columns:\n      given_name: fname\n      family_name: lname\n      email: email_address",
      config_hash: "mockhash3",
      state: "published",
      tier: null,
      created_by: "operator",
      created_at: "2026-09-21T12:00:00Z",
      published_at: "2026-09-21T12:00:00Z",
    };
  }
  // The Connections and Pipeline orgs (#1608). Each Connections org starts
  // with one Salesforce connection that a binding uses (so retiring it is the
  // server's 409) and one S3 connection nothing uses. Each Pipeline org
  // publishes TWO mapped sources, so an admin can build a pipeline of two
  // pulls, and holds two Salesforce connections and an S3 one to pull from.
  for (const device of ["dev", "ios", "android"]) {
    const conns = `connections-${device}`;
    state.connections[conns] = [
      sfConnection(
        `01jmconnc${device.padEnd(7, "0")}00000001`,
        "Acme production",
        "acme.my.salesforce.com",
      ),
      s3Connection(`01jmconnc${device.padEnd(7, "0")}00000002`, "old-drops", {
        display_name: "Old drop bucket",
        directions: ["ingress"],
      }),
    ];
    state.bindings[conns] = [
      {
        id: `01jmbindc${device.padEnd(7, "0")}00000001`,
        dataset: "default",
        connection_id: `01jmconnc${device.padEnd(7, "0")}00000001`,
        provider: "salesforce",
        direction: "ingress",
        source: "crm",
        read: { object: "Contact", mode: "incremental" },
        cadence: "0 * * * *",
        schedule_id: null,
        result_kinds: null,
        format: null,
        trigger: null,
        path_template: null,
        created_at: "2026-09-22T09:00:00Z",
      },
    ];
    const pipe = `pipeline-${device}`;
    state.connections[pipe] = [
      sfConnection(
        `01jmconnp${device.padEnd(7, "0")}00000001`,
        "Acme production",
        "acme.my.salesforce.com",
      ),
      sfConnection(
        `01jmconnp${device.padEnd(7, "0")}00000002`,
        "Acme EMEA",
        "acme-emea.my.salesforce.com",
      ),
      s3Connection(`01jmconnp${device.padEnd(7, "0")}00000003`, "pipeline-drops"),
    ];
    state.bindings[pipe] = [];
    state.resultDeliveries[pipe] = [];
    // One finished run, so a destination added here has something to deliver.
    state.jobs[pipe] = [
      {
        id: `01jmrunp${device.padEnd(7, "0")}00000000001`,
        org_id: pipe,
        kind: "run_all_incremental",
        params: {},
        state: "succeeded",
        priority: 0,
        idempotency_key: null,
        run_id: `01jmrunp${device.padEnd(7, "0")}00000000001`,
        attempt: 1,
        max_attempts: 3,
        error_class: null,
        error_detail: null,
        created_at: "2026-09-24T06:00:00Z",
        updated_at: "2026-09-24T06:03:00Z",
      },
    ];
    state.configs[pipe] = {
      ...state.configs[pipe],
      yaml: [
        "tenant: pipeline",
        "thresholds:",
        "  auto_merge: 0.95",
        "  review_low: 0.60",
        "survivorship:",
        "  email: [validated, recency]",
        "sources:",
        "  crm:",
        "    priority_rank: 1",
        "    columns:",
        "      given_name: fname",
        "      email: email_address",
        "  billing:",
        "    priority_rank: 2",
        "    columns:",
        "      given_name: first",
        "      email: mail",
      ].join("\n"),
    };
  }
  // The select-all journey needs a queue deeper than one 50-row page AND past
  // the 100-item typed-confirm threshold: 130 rows, resolved in one action.
  state.reviews["selectall-dev"] = Array.from({ length: 130 }, (_, index) => ({
    id: `01jmselrev${String(index + 1).padStart(4, "0")}`,
    subject_type: "pair",
    rec_a_key: `crm:S-${String(index)}`,
    rec_b_key: `billing:B-${String(index)}`,
    entity_id: null,
    reason: "gray_band",
    match_probability: 0.7 + index * 0.002,
    waterfall: { gamma_email: 1, mw_email: 1.2, mw_birth_date: -0.4, match_weight: 0.8 },
    status: "open",
    first_seen_run_id: "01jm0000000000000000000002",
    last_seen_run_id: "01jm0000000000000000000002",
    resolved_by: null,
    resolved_at: null,
  }));
  state.metrics["selectall-dev"].open_reviews = 130;
  // Golden records for the ad-hoc merge journey (its assertion write mutates
  // state, so it stays off the pixel-asserted acme-dev fixtures).
  state.golden["selectall-dev"] = Array.from({ length: 12 }, (_, index) => goldenRecord(index));
  // Scored pairs for the band-browse journey (its flag-write mutates state, so
  // it stays off the pixel-asserted acme-dev fixtures).
  state.matchScores["selectall-dev"] = Array.from({ length: 10 }, (_, index) => ({
    rec_a_key: `crm:S-${String(6000 + index)}`,
    rec_b_key: `billing:B-${String(8000 + index)}`,
    match_probability: 0.9 + index * 0.01,
    model_version: "mv-2026-09-23",
    evidence: { gamma_email: 2, mw_email: 4.1, match_weight: 5.2 },
    run_id: "01jm0000000000000000000002",
    scored_at: "2026-09-24T06:01:00Z",
  }));

  state.audit = {
    "acme-dev": [
      {
        id: 42,
        at: "2026-09-27T10:00:00Z",
        actor: "user:steward@acme.dev via key:mock",
        org: "acme-dev",
        action: "steward.resolve_review",
        detail: { review_id: "01jmrev00001", resolution: "match", status: "applied" },
      },
      {
        id: 41,
        at: "2026-09-27T09:00:00Z",
        actor: "user:admin@acme.dev via key:mock",
        org: "acme-dev",
        action: "schedule.create",
        detail: { schedule_id: "01jmsched00000000000000001" },
      },
      {
        id: 40,
        at: "2026-09-26T09:00:00Z",
        actor: "operator",
        org: "acme-dev",
        action: "org.upsert",
        detail: {},
      },
    ],
  };

  state.metrics["fresh-dev"] = {
    records: 0,
    entities: 0,
    duplicate_groups: 0,
    records_in_duplicate_groups: 0,
    open_reviews: 0,
    snapshot: 1,
  };
  state.reviews["fresh-dev"] = [];
  state.jobs["fresh-dev"] = [
    {
      id: "01jmfresh000000000000000f1",
      org_id: "fresh-dev",
      kind: "run_all_incremental",
      params: { source: "crm" },
      state: "failed",
      priority: 0,
      idempotency_key: "import:fresh-1",
      run_id: null,
      attempt: 1,
      max_attempts: 3,
      error_class: "precondition",
      error_detail: "no model_registry row has status='active'",
    },
    {
      id: "01jmfresh000000000000000f2",
      org_id: "fresh-dev",
      kind: "run_all_incremental",
      params: { source: "billing" },
      state: "failed",
      priority: 0,
      idempotency_key: "import:fresh-2",
      run_id: null,
      attempt: 1,
      max_attempts: 3,
      error_class: "precondition",
      error_detail: "no model_registry row has status='active'",
    },
  ];

  // The first results (#1350). A first-run org is fresh, delivered and trained:
  // its checklist offers the first full run. `firstdone-dev` is the same tenant
  // after that run, which is what someone arriving later sees.
  const delivered = (org) =>
    firstJob(org, "d", "run_all_incremental", "failed", {
      error_class: "precondition",
      error_detail: "no model_registry row has status='active'",
    });
  for (const org of FIRST_RUN_ORGS) {
    state.metrics[org] = {
      records: 0,
      entities: 0,
      duplicate_groups: 0,
      records_in_duplicate_groups: 0,
      open_reviews: 0,
      snapshot: 1,
    };
    state.reviews[org] = [];
    state.golden[org] = [];
    state.runs[org] = [];
    state.jobs[org] = [firstJob(org, "t", "train", "succeeded"), delivered(org)];
  }
  state.metrics["firstdone-dev"] = { ...FIRST_RESULTS, snapshot: 2 };
  state.reviews["firstdone-dev"] = [];
  state.runs["firstdone-dev"] = [firstRun(firstJobId("firstdone-dev", "r"))];
  state.jobs["firstdone-dev"] = [
    firstJob("firstdone-dev", "r", "run_all_full", "succeeded", {
      run_id: firstJobId("firstdone-dev", "r"),
    }),
    firstJob("firstdone-dev", "t", "train", "succeeded"),
    delivered("firstdone-dev"),
  ];

  // The version ledger starts with each org's active config as published v1.
  state.configVersions = {};
  for (const [org, config] of Object.entries(state.configs)) {
    state.configVersions[org] = [{ ...config }];
  }
  return state;
}

/**
 * A hash of this directory's sources as loaded, matching what
 * `tests/support/stale-servers.ts` computes from disk. Read at startup, so it
 * describes the code this process is actually running rather than the code on
 * disk now.
 */
const SOURCE_HASH = (() => {
  const dir = dirname(fileURLToPath(import.meta.url));
  const hash = createHash("sha256");
  for (const name of readdirSync(dir)
    .filter((n) => n.endsWith(".mjs") || n.endsWith(".json"))
    .sort()) {
    hash.update(name);
    hash.update(readFileSync(join(dir, name)));
  }
  return hash.digest("hex");
})();

let state = initialState();
/**
 * The params keys each schedulable kind's job reads — er-server's
 * `SCHEDULE_PARAM_KEYS` — and so the only ones the schedules list serves.
 */
const SCHEDULE_PARAM_KEYS = {
  extract: ["connection_id", "object", "source", "mode", "where", "exclude_converted_leads"],
  profile: ["subject", "source", "tier", "sample", "sample_seed", "exact_distinct"],
  run_all_full: ["skip_ingest", "segment"],
  run_all_incremental: ["skip_ingest", "segment"],
  correct: ["skip_ingest", "segment"],
  train: ["skip_ingest", "segment"],
  lake_maintain: [],
  apply_approved: [],
};

/** A schedule's stored params, projected to what its kind's job reads. */
function scheduleParamsView(kind, params) {
  const view = {};
  if (params === null || typeof params !== "object" || Array.isArray(params)) return view;
  for (const key of SCHEDULE_PARAM_KEYS[kind] ?? []) {
    if (key in params) view[key] = params[key];
  }
  return view;
}

/** Mints schedule ids; never reset, so an id is never reused. */
let scheduleSeq = 0;
// Counters for minted connection and binding ids, for the same reason.
let connectionSeq = 0;
let bindingSeq = 0;
let landSeq = 0;
let deliverSeq = 0;

/** The job kinds whose success is a run a destination can deliver. */
const DELIVERABLE_RUNS = ["run_all_full", "run_all_incremental", "correct", "apply_corrections"];

/**
 * A journal row's state as er-server reads it: a `queued` row whose job
 * already ended reads as failed, `internal` (`list_for_binding`,
 * `latest_by_binding`).
 */
function journalState(org, row) {
  if (row.state !== "queued") return row;
  const job = (state.jobs[org] ?? []).find((j) => j.id === row.job_id);
  if (!job || !["failed", "canceled"].includes(job.state)) return row;
  return {
    ...row,
    state: "failed",
    error_class: "internal",
    error_detail:
      job.error_detail ?? `the delivery job was ${job.state} before it recorded an outcome`,
  };
}

/** A journal row as `GET …/deliveries` serves it (`DeliveryItem`). */
function deliveryItem(org, stored) {
  const row = journalState(org, stored);
  const bucket = (state.connections[org] ?? []).find((c) => c.id === row.connection_id)?.settings
    ?.bucket;
  const uri = (key) => (key && bucket ? `s3://${bucket}/${key}` : null);
  return {
    id: row.id,
    binding_id: row.dataset_binding_id,
    connection_id: row.connection_id,
    run_id: row.run_id,
    kind: row.kind,
    format: row.format,
    snapshot: row.snapshot,
    config_version: row.config_version,
    trigger: row.delivery_trigger,
    state: row.state,
    attempts: row.attempts,
    job_id: row.job_id,
    key: row.object_key,
    location: uri(row.object_key),
    manifest: uri(row.manifest_key),
    rows: row.rows,
    bytes: row.bytes,
    sha256: row.sha256,
    error_class: row.error_class,
    error_detail: row.error_detail,
    sent_at: row.sent_at,
    created_at: row.created_at,
    updated_at: row.updated_at,
  };
}

/** A destination's journal, newest first, as the server orders it. */
function journalFor(org, bindingId) {
  return (state.resultDeliveries[org] ?? [])
    .filter((row) => row.dataset_binding_id === bindingId)
    .sort((a, b) =>
      a.created_at === b.created_at
        ? b.id.localeCompare(a.id)
        : b.created_at.localeCompare(a.created_at),
    );
}

/**
 * `BindingItem.last_delivery`: every kind of the destination's most recent
 * run, summarised as er-server's `last_deliveries` does — `failed` when any
 * kind failed, else `queued` while any is on its way, else `sent`.
 */
function lastDelivery(org, binding) {
  if (binding.direction !== "egress") return null;
  const rows = journalFor(org, binding.id);
  const latest = rows[0];
  if (!latest) return null;
  const summary = {
    run_id: latest.run_id,
    state: "sent",
    sent: [],
    failed: [],
    at: latest.updated_at,
  };
  for (const stored of rows
    .filter((row) => row.run_id === latest.run_id)
    .sort((a, b) => a.kind.localeCompare(b.kind))) {
    const row = journalState(org, stored);
    if (row.updated_at > summary.at) summary.at = row.updated_at;
    if (row.state === "sent") summary.sent.push(row.kind);
    else if (row.state === "failed") {
      summary.state = "failed";
      summary.failed.push({ kind: row.kind, error_class: row.error_class });
    } else if (summary.state !== "failed") summary.state = "queued";
  }
  return summary;
}

/** Where a kind of a run lands: the connection's prefix, then the rendered template. */
function deliveryKey(prefix, binding, runId, kind) {
  const rendered = String(binding.path_template ?? "{dataset}/{run_id}/{kind}.{format}")
    .replaceAll("{dataset}", binding.dataset)
    .replaceAll("{run_id}", runId)
    .replaceAll("{kind}", kind)
    .replaceAll("{format}", binding.format)
    .replaceAll("{snapshot}", "3")
    .replaceAll("{date}", new Date().toISOString().slice(0, 10));
  return prefix ? `${String(prefix).replace(/\/+$/, "")}/${rendered}` : rendered;
}

/** A binding as er-server serves it: the stored row plus its last delivery. */
function bindingView(org, binding) {
  return { ...binding, last_delivery: lastDelivery(org, binding) };
}
/** `SCHEDULABLE_KINDS` in rust/crates/er-server/src/lib.rs. */
const SCHEDULABLE_KINDS = [
  "run_all_full",
  "run_all_incremental",
  "correct",
  "train",
  "lake_maintain",
  "apply_approved",
  "profile",
  "extract",
];

/** The one 1–100 projection, exactly as er-server ships it: the display
 * integer is the floor of 100·p, absent when there is no score. Both sides
 * run IEEE-754 doubles, so the floor agrees bit-for-bit on the same input.
 * Everything the mock serves with a `match_probability` passes through here —
 * a UI that renders the shipped integer can only be tested against a mock
 * that ships it. */
function withConfidence(row) {
  if (row.match_probability === null || row.match_probability === undefined) return row;
  return { ...row, confidence: Math.floor(row.match_probability * 100) };
}

function send(res, status, body) {
  const payload = JSON.stringify(body);
  const req = res.req;
  if (WRITE_LOG && req && WRITE_METHODS.has(req.method ?? "")) {
    const path = new URL(req.url ?? "/", "http://mock").pathname;
    appendFileSync(WRITE_LOG, `${JSON.stringify({ method: req.method, path, status, body })}\n`);
  }
  res.writeHead(status, {
    "content-type": "application/json",
    "content-length": Buffer.byteLength(payload),
  });
  res.end(payload);
}

/** Stream an Arrow IPC body (golden-records data lane), with the snapshot + next
 * cursor in headers — the same binary wire the real er-server serves. */
function sendArrow(res, bytes, snapshot, nextCursor) {
  const buf = Buffer.from(bytes);
  const headers = {
    "content-type": "application/vnd.apache.arrow.stream",
    "content-length": buf.length,
    "x-er-snapshot": String(snapshot),
  };
  if (nextCursor) headers["x-er-next-cursor"] = nextCursor;
  res.writeHead(200, headers);
  res.end(buf);
}

function readBody(req) {
  return new Promise((resolve) => {
    let data = "";
    req.on("data", (chunk) => (data += chunk));
    req.on("end", () => {
      try {
        resolve(data ? JSON.parse(data) : {});
      } catch {
        resolve({});
      }
    });
  });
}

/** The indented body of one top-level yaml block (`sources:`, `blocking:`…), or "". */
function topBlock(yaml, name) {
  const lines = String(yaml ?? "").split("\n");
  const start = lines.findIndex((line) => line === `${name}:`);
  if (start < 0) return "";
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((line) => line !== "" && !line.startsWith(" "));
  // trimEnd: a serializer's trailing newline is not a block change.
  return rest
    .slice(0, end < 0 ? undefined : end)
    .join("\n")
    .trimEnd();
}

function sourcesBlock(yaml) {
  return topBlock(yaml, "sources");
}

/** The source names a config yaml declares, mirroring erserver's import check. */
function sourceNames(yaml) {
  return [...sourcesBlock(yaml).matchAll(/^ {2}(\w+):/gm)].map((found) => found[1]);
}

/** True when the org's active config declares the account entity type — the
 * read API then serves the company/domain projection instead of person fields. */
function isAccountOrg(org) {
  return /(^|\n)entity_type:\s*account\b/.test(state.configs[org]?.yaml ?? "");
}

function stageAssertion(org, body) {
  const assertion = {
    assertion_id: `01jmassertnew${String((state.assertions[org] ?? []).length)}`,
    rec_a_key: String(body.a ?? ""),
    rec_b_key: String(body.b ?? ""),
    kind: body.kind === "always" ? "always" : "never",
    active: true,
    created_by: "user:mock via key:mock",
    created_at: "2026-09-26T12:00:00Z",
    retracted_by: null,
    retracted_at: null,
    note: typeof body.note === "string" ? body.note : null,
  };
  (state.assertions[org] ??= []).unshift(assertion);
  // The server's answer (`add_assertion`): the rule is a STAGED action,
  // with the `apply_corrections` job it was handed to when `apply_now`
  // (`StagedApplied`), and none when not (`staged_response`). This mock
  // used to answer `applied` with no job, so the merge dialog's copy only
  // ever exercised a branch production never reaches.
  const action_id = `${assertion.assertion_id}-action`;
  if (body.apply_now !== true) {
    return { status: "staged", action_id, pending_until_next_reconcile: false };
  }
  const apply_job = registerApplyJob(org, (runId) => {
    if (assertion.kind === "always") {
      applyMerge(org, assertion.rec_a_key, [assertion.rec_b_key], runId);
    }
  });
  return {
    status: "staged",
    action_id,
    pending_until_next_reconcile: false,
    apply_job,
  };
}

async function answerEntityMerge(req, res, org, entity, phase) {
  const body = await readBody(req);
  if (body.target_id === entity) return send(res, 422, { detail: "choose different entities" });
  const source = entityDetail(org, entity);
  const target = entityDetail(org, body.target_id);
  if (!source || !target) return send(res, 404, { detail: "entity not found" });
  const source_members = source.members.map((member) => member.record_key).sort();
  const target_members = target.members.map((member) => member.record_key).sort();
  const pair = [source_members[0], target_members[0]].sort();
  const version = createHash("sha256")
    .update(JSON.stringify([source, target]))
    .digest("hex");

  if (phase === "preview") {
    return send(res, 200, {
      version,
      source: source.golden,
      target: target.golden,
      source_members,
      target_count: target_members.length,
      pair,
    });
  }
  if (body.version !== version) return send(res, 409, { detail: "review the refreshed preview" });
  return send(
    res,
    201,
    stageAssertion(org, {
      kind: "always",
      a: pair[0],
      b: pair[1],
      note: "ad-hoc merge from records",
      apply_now: true,
    }),
  );
}

async function answerUnmerge(req, res, org, entity, phase) {
  const body = await readBody(req);
  const detail = entityDetail(org, entity);
  if (!detail) return send(res, 404, { detail: "not found" });
  const selection = new Set(Array.isArray(body.records) ? body.records : []);
  const members = detail.members.map((member) => member.record_key).sort();
  const records = members.filter((key) => selection.has(key));
  const retained = members.filter((key) => !selection.has(key));
  if (records.length === 0 || retained.length === 0) {
    return send(res, 422, { detail: "keep at least one selected and one unselected record" });
  }
  const plan = { records, representative: retained[0], remaining: retained.length };
  if (phase === "preview") return send(res, 200, plan);
  if (
    phase === "confirm" &&
    (body.representative !== plan.representative ||
      body.remaining !== plan.remaining ||
      JSON.stringify(body.records) !== JSON.stringify(plan.records))
  ) {
    return send(res, 409, { detail: "the entity changed while you reviewed the split" });
  }
  // The server's `UnmergeApplied`: one never-rule per record split off (each
  // against the one member it keeps), the staged actions, and the
  // `apply_corrections` job that will reconcile them (registerApplyJob:
  // in a watch org the split lands when that job succeeds).
  const key = `${org}/${entity}`;
  const jobId = registerApplyJob(org, (runId) => {
    applySplit(key, records, runId);
  });
  return send(res, 200, {
    status: "applied",
    pairs: records.length,
    action_ids: records.map((_, index) => `${jobId}-action-${String(index)}`),
    apply_job: jobId,
  });
}

function entityDetail(org, entityId) {
  const rows = state.golden[org] ?? [];
  const golden = rows.find((row) => row.id === entityId);
  if (!golden) return null;
  // Merged into another entity: retired, as the reconciler leaves it.
  if (state.mergedInto[`${org}/${entityId}`]) return null;
  const index = rows.indexOf(golden);
  const multi = index % 3 === 0; // every third entity has two source records
  let members = [
    {
      source_system: "crm",
      source_record_id: `C-${String(5000 + index)}`,
      record_key: `crm:C-${String(5000 + index)}`,
      assigned_at: "2026-09-23T06:03:00Z",
      run_id: "01jm0000000000000000000001",
    },
    ...(multi
      ? [
          {
            source_system: "webforms",
            source_record_id: `W-${String(9000 + index)}`,
            record_key: `webforms:W-${String(9000 + index)}`,
            assigned_at: "2026-09-24T06:01:00Z",
            run_id: "01jm0000000000000000000002",
          },
        ]
      : []),
  ];
  const lineage = [
    {
      attribute: "email",
      record_key: members[0].record_key,
      source_system: "crm",
      source_record_id: members[0].source_record_id,
      rule: "source_priority",
    },
    {
      attribute: "given_name",
      record_key: members[members.length - 1].record_key,
      source_system: members[members.length - 1].source_system,
      source_record_id: members[members.length - 1].source_record_id,
      rule: "most_complete",
    },
  ];
  const events = [
    {
      id: `01jmevent1${entityId.slice(-8)}`,
      seq: 1,
      run_id: "01jm0000000000000000000001",
      event_type: "created",
      details: {},
      occurred_at: "2026-09-23T06:03:00Z",
    },
    ...(multi
      ? [
          {
            id: `01jmevent2${entityId.slice(-8)}`,
            seq: 2,
            run_id: "01jm0000000000000000000002",
            event_type: "member_added",
            // The reconciler's shape (`er-reconcile/src/reconcile.rs`): every
            // membership event carries the keys it moved as `member_keys`.
            details: { member_keys: [members[1].record_key] },
            occurred_at: "2026-09-24T06:01:00Z",
          },
        ]
      : []),
  ];
  // An unmerged member disappears from the entity (after lineage/events were
  // built from the full list, so index math above never sees a hole), and the
  // split's own history event follows the built ones.
  const key = `${org}/${entityId}`;
  members = [...members, ...(state.absorbed[key] ?? [])];
  const extracted = state.unmerged[key];
  if (extracted) members = members.filter((member) => !extracted.has(member.record_key));
  for (const event of state.entityEvents[key] ?? []) {
    events.push({ ...event, seq: events.length + 1 });
  }
  return { golden, members, lineage, events };
}

/** The one dataset every fixture org has, as the dataset detail route shapes
 * it (name/display/entity_type/state/version/timestamps — never env). */
const mockDataset = (org) => ({
  name: "default",
  display_name: null,
  entity_type: org.name === "orgs-dev" ? "account" : "person",
  state: org.state === "provisioning" ? "provisioning" : org.state,
  active_config_version: org.active_config_version ?? 1,
  sample: false,
  created_at: org.created_at,
  updated_at: org.created_at,
});

function storeConfigDraft(state, org, yamlText) {
  const rows = (state.configVersions[org] ??= []);
  const version = rows.length + 1;
  rows.push({
    version,
    yaml: yamlText,
    config_hash: `mockhash-v${version}`,
    state: "draft",
    tier: null,
    created_by: "user:mock via key:mock",
    created_at: "2026-09-27T12:00:00Z",
    published_at: null,
  });
  return { org, version, config_hash: `mockhash-v${version}`, state: "draft" };
}

function reviewedDraft(state, org, body) {
  const doc = parseDocument(state.configs[org].yaml);
  if (doc.getIn(["sources", body.name]) !== undefined) {
    return null;
  }
  doc.setIn(
    ["sources", body.name],
    doc.createNode({
      adapter: "csv",
      priority_rank: body.priority_rank,
      record_id_column: body.record_id_column,
      updated_at_column: body.updated_at_column,
      date_format: body.date_format,
      columns: Object.fromEntries(
        body.mappings.map(({ attribute, column }) => [attribute, column]),
      ),
    }),
  );
  return storeConfigDraft(state, org, doc.toString());
}

function sampleJob(state, org, source) {
  // Succeeds instantly, like mock train, so job-detail's success CTA renders
  // on the first refetch instead of the suite simulating a dispatcher. A
  // tour founder's sample run is the exception: it runs, to be watched.
  const tour = isTourOrg(org);
  const job = {
    id: `01jmimport${String(Object.values(state.jobs).flat().length).padStart(4, "0")}`,
    org_id: org,
    kind: "run_all_incremental",
    params: { source },
    state: tour ? "queued" : "succeeded",
    priority: 0,
    idempotency_key: `import:${source}`,
    run_id: null,
    attempt: tour ? 0 : 1,
    max_attempts: 3,
    error_class: null,
    error_detail: null,
    ...jobTimestamps(),
  };
  (state.jobs[org] ??= []).unshift(job);
  if (tour) {
    state.advancing[job.id] = -1;
    if (org.startsWith("tourfail-")) state.failing.add(job.id);
    else state.pendingApplies[job.id] = (id) => tourResults(state, org, id);
  }
  return job;
}

function activationReceipt(state, accepted) {
  const jobs = state.jobs[accepted.org];
  const receipt = accepted.receipt;
  const sample = jobs.find((job) => job.id === receipt.sample_job_id);
  return {
    ...receipt,
    train_state: jobs.find((job) => job.id === receipt.train_job_id)?.state ?? null,
    rebuild_state: jobs.find((job) => job.id === receipt.rebuild_job_id)?.state ?? null,
    sample_state: sample.state,
    run_id: sample.run_id,
  };
}

function publishJobs(state, org, row) {
  const enqueued = ["train", "run_all_full"].map((kind, index) => ({
    id: `01jmpublish${kind.replace(/_/g, "")}${String(
      Object.values(state.jobs).flat().length + index,
    ).padStart(3, "0")}`,
    org_id: org,
    kind,
    params: kind === "run_all_full" ? { skip_ingest: true } : {},
    // Instantly succeeded, like mock train: the queue's serialization is
    // the real stack's concern, not this suite's.
    state: "succeeded",
    priority: 0,
    idempotency_key: `publish:${String(row.version)}:${kind}`,
    run_id: null,
    attempt: 1,
    max_attempts: 3,
    error_class: null,
    error_detail: null,
  }));
  for (const job of enqueued) (state.jobs[org] ??= []).unshift(job);
  return enqueued;
}

/**
 * The org's dataset rows, seeded on first read from the org itself.
 *
 * Lazy rather than seeded up front because every fixture org — including the
 * per-project mutation orgs minted in a loop — has exactly one dataset named
 * `default`, mirroring the backend's convergence sweep. `datasets-dev` is the
 * one exception and declares its own rows below.
 */
function datasetsFor(state, orgName) {
  const org = state.orgs[orgName];
  if (!org) return null;
  state.datasets[orgName] ??= [mockDataset(org)];
  return state.datasets[orgName];
}

const PRICING = JSON.parse(
  readFileSync(new URL("../../src/lib/pricing/reference.json", import.meta.url), "utf8"),
);

const server = http.createServer((req, res) => {
  void (async () => {
    const url = new URL(req.url, `http://localhost:${PORT}`);
    const path = url.pathname;

    if (path === "/healthz") return send(res, 200, { status: "ok" });
    // The BFF's own readiness probe (/api/healthz) calls this. Answered here so
    // the mock is not asymmetric with the real router, which has carried both
    // since before the chart read either one: a mock serving /healthz but not
    // /readyz would make a readiness check look broken under test for a reason
    // that has nothing to do with the code under test. The real handler reports
    // its backing store, so this does too.
    if (path === "/readyz") return send(res, 200, { ready: true, store: "mock", reason: null });

    // ---- the public price estimate: the record count alone sets the price ---
    // Answered before the credential check, as the real route is. The figures
    // are the ones er-server publishes in reference.json; it computes no savings.
    if (path === "/api/pricing/estimate" && req.method === "POST") {
      const { quote } = await readBody(req);
      if (!quote) return send(res, 200, { quote: null, savings: null });
      const { records, term: selected, support } = quote;
      const example = PRICING.exampleQuotes.find((row) => records <= row.records);
      return send(res, 200, {
        quote: example
          ? { ...(support ? example.supported : example.base), records, selected }
          : { status: "contact-sales", records, selected },
        savings: null,
      });
    }

    // ---- the mock Google (ERWEB_OIDC_GOOGLE_ISSUER points here, #1399) ------
    if (path.startsWith("/oidc/") && (await handleOidc(req, res, url, PORT))) return;

    // ---- scripted Anthropic endpoint (ANTHROPIC_BASE_URL points here) ------
    // Turn 1 (no tool_result yet): a get_metrics tool_use. Turn 2: the answer.
    // Emits the SDK's expected SSE frames so the REAL tool loop runs in tests.
    if (path === "/anthropic/v1/messages" && req.method === "POST") {
      const body = await readBody(req);
      const messages = Array.isArray(body.messages) ? body.messages : [];
      // Enrichment (PR 2.3) is a NON-streaming structured-output call: one text
      // block whose JSON matches ENRICH_SCHEMA. The addr_unit fill always
      // survives (seed is null); the birth_date one is a deliberate no-op (seed
      // is 1970-01-01) that the BFF must drop — exercising the no-op filter.
      // V6 adjudication is ALSO a non-streaming structured-output call, so the
      // two have to be told apart or the adjudicator receives enrichment's
      // payload, finds no `verdict`, and the route 502s. The system prompt is
      // the discriminator: it is the one part of the request that names the
      // task, and both callers set it from their own pure module.
      const hasToolResult = messages.some(
        (message) =>
          Array.isArray(message.content) &&
          message.content.some((block) => block?.type === "tool_result"),
      );
      res.writeHead(200, {
        "content-type": "text/event-stream",
        "cache-control": "no-cache",
      });
      const frame = (event, data) =>
        res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
      const messageStart = (id) =>
        frame("message_start", {
          type: "message_start",
          message: {
            id,
            type: "message",
            role: "assistant",
            content: [],
            model: String(body.model ?? "mock"),
            stop_reason: null,
            stop_sequence: null,
            usage: { input_tokens: 10, output_tokens: 1 },
          },
        });
      if (!hasToolResult) {
        // V9: a question about suppressing gets a `propose_actions` tool_use
        // instead of the metrics one, so the functional tier can drive a real
        // confirm card. Discriminated on the QUESTION rather than on the tool
        // list, so the existing "How big is this workspace?" spec is untouched.
        // The tool is only offered to a steward+, so a viewer's run still gets
        // metrics here and the gate is exercised from both sides.
        const asksToSuppress = messages.some(
          (message) => typeof message.content === "string" && /suppress/i.test(message.content),
        );
        const offersPropose = (body.tools ?? []).some((tool) => tool?.name === "propose_actions");
        const proposing = asksToSuppress && offersPropose;
        const toolInput = proposing
          ? {
              actions: [
                {
                  kind: "suppress_record",
                  subject: "crm:C-1000",
                  rationale: "duplicate of crm:C-1001 and not updated since 2019",
                },
              ],
            }
          : {};
        messageStart("msg_mock_tool_turn");
        frame("content_block_start", {
          type: "content_block_start",
          index: 0,
          content_block: {
            type: "tool_use",
            id: "toolu_mock_1",
            name: proposing ? "propose_actions" : "get_metrics",
            input: {},
          },
        });
        frame("content_block_delta", {
          type: "content_block_delta",
          index: 0,
          delta: { type: "input_json_delta", partial_json: JSON.stringify(toolInput) },
        });
        frame("content_block_stop", { type: "content_block_stop", index: 0 });
        frame("message_delta", {
          type: "message_delta",
          delta: { stop_reason: "tool_use", stop_sequence: null },
          usage: { output_tokens: 5 },
        });
        frame("message_stop", { type: "message_stop" });
      } else {
        let metricsText = "the metrics lookup failed";
        outer: for (const message of messages) {
          if (!Array.isArray(message.content)) continue;
          for (const block of message.content) {
            if (block?.type === "tool_result") {
              try {
                const parsed = JSON.parse(String(block.content));
                metricsText = `Your workspace holds ${parsed.entities} golden entities resolved from ${parsed.records} records, with ${parsed.open_reviews} open reviews.`;
              } catch {
                /* keep fallback */
              }
              break outer;
            }
          }
        }
        messageStart("msg_mock_answer_turn");
        frame("content_block_start", {
          type: "content_block_start",
          index: 0,
          content_block: { type: "text", text: "" },
        });
        for (const chunk of metricsText.match(/.{1,24}/g) ?? []) {
          frame("content_block_delta", {
            type: "content_block_delta",
            index: 0,
            delta: { type: "text_delta", text: chunk },
          });
        }
        frame("content_block_stop", { type: "content_block_stop", index: 0 });
        frame("message_delta", {
          type: "message_delta",
          delta: { stop_reason: "end_turn", stop_sequence: null },
          usage: { output_tokens: 30 },
        });
        frame("message_stop", { type: "message_stop" });
      }
      res.end();
      return;
    }
    // Identity, for the functional tier's staleness guard: a hash of the
    // sources THIS process loaded. `reuseExistingServer` adopts whatever is
    // listening, so a server from an earlier code state would otherwise serve
    // confident wrong answers with no symptom — see
    // `tests/support/stale-servers.ts`.
    if (path === "/__source" && req.method === "GET") {
      return send(res, 200, { hash: SOURCE_HASH });
    }
    if (path === "/__reset" && req.method === "POST") {
      state = initialState();
      return send(res, 200, { reset: true });
    }
    // Test control (#1608): a delivery lands in one source, as a pull's run
    // would land it, so the Pipeline spec can watch a pull arrive. The
    // receipt is the shape `/imports/recent` serves, stamped now; its id
    // sorts after every fixture's, so it is the source's newest.
    if (path === "/__land" && req.method === "POST") {
      const body = await readBody(req);
      const org = String(body.org ?? "");
      const source = String(body.source ?? "");
      landSeq += 1;
      const receipt = {
        id: `01jmbatchland${String(landSeq).padStart(13, "0")}`,
        run_id: "01jm0000000000000000000002",
        source_system: source,
        path: `/drop/${source}.csv`,
        new_count: Number(body.new_count ?? 0),
        changed_count: Number(body.changed_count ?? 0),
        unchanged_count: 0,
        tombstone_count: 0,
        resurrected_count: 0,
        full_refresh_keys: false,
        matched_count: null,
        review_count: null,
        unmatched_count: null,
        screened_at: null,
        created_at: new Date().toISOString(),
      };
      (state.receipts[org] ??= []).push(receipt);
      return send(res, 200, receipt);
    }
    // Test-only: play the dispatcher for an org's queued `deliver` jobs
    // (#1607). Each writes its run's kinds — those not already sent — as
    // `outcome` (`sent`, or `failed` with `error_class`/`error_detail`), and
    // settles as er-server's settle does: succeeded when every kind went,
    // failed (with the summary line) when any did not.
    if (path === "/__deliver" && req.method === "POST") {
      const body = await readBody(req);
      const org = String(body.org ?? "");
      const outcome = body.outcome === "failed" ? "failed" : "sent";
      const errorClass = String(body.error_class ?? "access");
      const errorDetail = String(body.error_detail ?? ACCESS_DENIED);
      const jobs = (state.jobs[org] ?? []).filter(
        (job) => job.kind === "deliver" && job.state === "queued",
      );
      for (const job of jobs) {
        const binding = (state.bindings[org] ?? []).find((b) => b.id === job.params.binding_id);
        if (!binding) continue;
        const bucket = (state.connections[org] ?? []).find((c) => c.id === binding.connection_id);
        const rows = (state.resultDeliveries[org] ??= []);
        const now = new Date().toISOString();
        const failures = [];
        for (const kind of binding.result_kinds ?? []) {
          let row = rows.find(
            (r) =>
              r.dataset_binding_id === binding.id &&
              r.run_id === job.params.run_id &&
              r.kind === kind,
          );
          if (row?.state === "sent") continue;
          if (!row) {
            row = journalRow(binding, job.params.run_id, kind, {
              delivery_trigger: job.params.trigger,
              object_key: deliveryKey(bucket?.settings?.prefix, binding, job.params.run_id, kind),
              created_at: now,
            });
            rows.push(row);
          }
          Object.assign(row, {
            state: outcome,
            attempts: row.attempts + 1,
            job_id: job.id,
            updated_at: now,
          });
          if (outcome === "sent") {
            Object.assign(row, {
              manifest_key: `${row.object_key}.manifest.json`,
              rows: 1204,
              bytes: 88412,
              sha256: "9f2c4e1b7a63d05e8c41f2a9b6d3e7c05a18f4b2c9d6e3a70b15c8f2e4d9a6b1",
              error_class: null,
              error_detail: null,
              sent_at: now,
            });
          } else {
            Object.assign(row, { error_class: errorClass, error_detail: errorDetail });
            failures.push(`${kind} (${errorClass}): ${errorDetail}`);
          }
        }
        Object.assign(job, {
          state: failures.length === 0 ? "succeeded" : "failed",
          attempt: 1,
          error_class: failures.length === 0 ? null : "precondition",
          error_detail:
            failures.length === 0
              ? null
              : `${String(failures.length)} of ${String((binding.result_kinds ?? []).length)} result kind(s) were not delivered: ${failures.join("; ")}`,
          updated_at: now,
        });
      }
      return send(res, 200, { settled: jobs.length });
    }

    let match;
    const auth = req.headers.authorization ?? "";
    if (
      (match =
        /^\/internal\/web\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/entities\/([^/]+)\/split\/(preview|confirm)$/.exec(
          path,
        )) &&
      req.method === "POST"
    ) {
      // The BFF resolves the fixture's real web session and forwards its token.
      if (!auth.startsWith("Session ") || auth.length <= 8) {
        return send(res, 401, { detail: "missing or invalid credentials" });
      }
      return answerUnmerge(req, res, match[1], match[2], match[3]);
    }

    if (
      (match =
        /^\/internal\/web\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/entities\/([^/]+)\/merge\/(preview|confirm)$/.exec(
          path,
        )) &&
      req.method === "POST"
    ) {
      if (!auth.startsWith("Session ") || auth.length <= 8) {
        return send(res, 401, { detail: "missing or invalid credentials" });
      }
      return answerEntityMerge(req, res, match[1], match[2], match[3]);
    }

    if (!auth.startsWith("Bearer ") || auth.length <= 7) {
      return send(res, 401, { detail: "missing or invalid credentials" });
    }

    if (path === "/v1/orgs" && req.method === "GET") {
      return send(res, 200, Object.values(state.orgs));
    }
    if (path === "/v1/orgs" && req.method === "POST") {
      const body = await readBody(req);
      const name = String(body.name ?? "");
      if (!/^[a-z0-9][a-z0-9_-]*$/.test(name)) return send(res, 422, { detail: "bad name" });
      // The founder's choice (#1721): the default dataset is provisioned as
      // that type, and anything but the two supported models is refused.
      const entityType = body.entity_type ?? "person";
      if (entityType !== "person" && entityType !== "account") {
        return send(res, 422, {
          detail: `entity_type must be 'person' or 'account', not '${String(entityType)}'`,
        });
      }
      if (name.startsWith("flaky-") && !state.failedOnce.has(name)) {
        state.failedOnce.add(name);
        return send(res, 503, { detail: "provisioning failed (mock: first attempt)" });
      }
      if (!state.orgs[name]) {
        state.orgs[name] = {
          id: `uuid-${name}`,
          name,
          state: "provisioning",
          active_config_version: 1,
          drop_root: `/dev/drop/${name}`,
          created_at: "2026-09-26T09:00:00Z",
          resources: { duckdb_threads: 2, duckdb_memory_limit: "4GB" },
        };
        state.datasets[name] = [{ ...mockDataset(state.orgs[name]), entity_type: entityType }];
        state.pollsUntilActive[name] = 2;
        state.metrics[name] = {
          records: 0,
          entities: 0,
          duplicate_groups: 0,
          records_in_duplicate_groups: 0,
          // Zero, not absent: a review decision decrements it.
          open_reviews: 0,
          snapshot: 1,
        };
        state.configs[name] = starterConfig(name);
        state.configVersions[name] = [{ ...state.configs[name] }];
        if (isTourOrg(name)) WATCH_ORGS.add(name);
        state.golden[name] = [];
        state.runs[name] = [];
        state.reviews[name] = [];
        state.jobs[name] = [
          {
            id: `01jmprov${name.slice(0, 8).padEnd(8, "0")}`,
            org_id: name,
            kind: "provision",
            params: {},
            state: "running",
            priority: 0,
            idempotency_key: `provision:${name}`,
            run_id: null,
            attempt: 1,
            max_attempts: 3,
            error_class: null,
            error_detail: null,
          },
        ];
      }
      return send(res, 201, {
        name,
        tenant: `t_${name}_mock`,
        config_version: 1,
        state: "provisioning",
        job_id: state.jobs[name][0].id,
        admin_key_id: `onetime-${name}`,
        admin_key: `erk_onetime${name.replaceAll(/[^a-z0-9]/g, "")}_secret`,
      });
    }
    if (path === "/v1/jobs" && req.method === "GET") {
      const all = Object.values(state.jobs).flat();
      const org = url.searchParams.get("org");
      const jobState = url.searchParams.get("state");
      const limit = Number(url.searchParams.get("limit") ?? 50);
      return send(
        res,
        200,
        all
          .filter((job) => (org ? job.org === org : true))
          .filter((job) => (jobState ? job.state === jobState : true))
          .slice(0, limit),
      );
    }

    if ((match = /^\/v1\/orgs\/([^/]+):suspend$/.exec(path)) && req.method === "POST") {
      const org = state.orgs[match[1]];
      if (!org) return send(res, 404, { detail: "not found" });
      if (org.state !== "active") return send(res, 409, { detail: "only active orgs suspend" });
      org.state = "suspended";
      return send(res, 200, { name: org.name, state: "suspended" });
    }
    if ((match = /^\/v1\/orgs\/([^/]+):resume$/.exec(path)) && req.method === "POST") {
      const org = state.orgs[match[1]];
      if (!org) return send(res, 404, { detail: "not found" });
      if (org.state !== "suspended") return send(res, 409, { detail: "nothing to resume" });
      org.state = "active";
      return send(res, 200, { name: org.name, state: "active" });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/resources$/.exec(path)) && req.method === "PATCH") {
      const org = state.orgs[match[1]];
      if (!org) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      const next = { ...(org.resources ?? { duckdb_threads: null, duckdb_memory_limit: null }) };
      if (body.duckdb_threads !== undefined) next.duckdb_threads = body.duckdb_threads;
      if (body.duckdb_memory_limit !== undefined)
        next.duckdb_memory_limit = body.duckdb_memory_limit;
      if (body.duckdb_threads === undefined && body.duckdb_memory_limit === undefined) {
        return send(res, 422, { detail: "provide duckdb_threads and/or duckdb_memory_limit" });
      }
      org.resources = next;
      return send(res, 200, next);
    }
    if (path === "/v1/audit" && req.method === "GET") {
      const org = url.searchParams.get("org");
      const all = Object.values(state.audit ?? {}).flat();
      return send(
        res,
        200,
        all.filter((row) => (org ? row.org === org : true)).sort((a, b) => b.id - a.id),
      );
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/audit$/.exec(path)) && req.method === "GET") {
      const action = url.searchParams.get("action");
      const rows = (state.audit?.[match[1]] ?? []).filter((row) =>
        action ? row.action === action : true,
      );
      return send(res, 200, rows);
    }
    // Datasets (the switchover): every fixture org carries one named
    // `default`, mirroring the backend's convergence sweep, except
    // `datasets-dev` which carries two so the switcher and manage journeys
    // have something to switch between. The entity_type follows the org
    // fixture so orgs-dev reads as an account dataset.
    if ((match = /^\/v1\/orgs\/([^/]+)\/datasets$/.exec(path)) && req.method === "GET") {
      const rows = datasetsFor(state, match[1]);
      if (!rows) return send(res, 404, { detail: "not found" });
      return send(res, 200, rows);
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/datasets$/.exec(path)) && req.method === "POST") {
      const rows = datasetsFor(state, match[1]);
      if (!rows) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      const name = String(body.name ?? "").trim();
      if (name === "") return send(res, 422, { detail: "name is required" });
      // A sample dataset (#1787) is free records up to the bundle's size, so
      // the real server takes `sample: true` from the operator token alone.
      const sample = body.sample === true;
      if (sample && auth !== "Bearer mock-operator-token") {
        return send(res, 403, { detail: "operator token required" });
      }
      if (rows.some((d) => d.name === name)) {
        return send(res, 409, { detail: `dataset '${name}' already exists in org '${match[1]}'` });
      }
      const row = {
        name,
        display_name: body.display_name ?? null,
        entity_type: body.entity_type === "account" ? "account" : "person",
        sample,
        // Born provisioning, exactly as the real create does: the wizard
        // polls the detail endpoint from here. `pollsUntilActive` lets a spec
        // watch the pending state before it flips.
        state: "provisioning",
        active_config_version: null,
        created_at: "2026-09-24T07:00:00Z",
        updated_at: "2026-09-24T07:00:00Z",
      };
      rows.push(row);
      state.datasetPollsUntilActive[`${match[1]}/${name}`] = 1;
      return send(res, 202, {
        name,
        state: "provisioning",
        job_id: `01jmdsprov${name.slice(0, 8)}`,
      });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)$/.exec(path)) && req.method === "GET") {
      const rows = datasetsFor(state, match[1]);
      if (!rows) return send(res, 404, { detail: "not found" });
      const row = rows.find((d) => d.name === match[2]);
      if (!row) return send(res, 404, { detail: "not found" });
      // Provisioning resolves on a later poll, the way the org detail does,
      // so the wizard's pending state is observable rather than theoretical.
      if (row.state === "provisioning") {
        const key = `${match[1]}/${row.name}`;
        const left = (state.datasetPollsUntilActive[key] ?? 0) - 1;
        state.datasetPollsUntilActive[key] = left;
        if (left <= 0) {
          row.state = "active";
          row.active_config_version = 1;
        }
      }
      return send(res, 200, row);
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)$/.exec(path)) && req.method === "PATCH") {
      const rows = datasetsFor(state, match[1]);
      const row = rows?.find((d) => d.name === match[2]);
      if (!row) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      // Unknown fields are a 422, as the real PATCH refuses them: `sample`
      // above all, which no PATCH may set (#1787).
      const unknown = Object.keys(body).filter((key) => key !== "display_name");
      if (unknown.length > 0) {
        return send(res, 422, { detail: `unknown field \`${unknown[0]}\`` });
      }
      row.display_name = body.display_name ?? null;
      return send(res, 200, row);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/(suspend|resume)$/.exec(path)) &&
      req.method === "POST"
    ) {
      const rows = datasetsFor(state, match[1]);
      const row = rows?.find((d) => d.name === match[2]);
      if (!row) return send(res, 404, { detail: "not found" });
      const want = match[3] === "suspend" ? "active" : "suspended";
      if (row.state !== want) {
        return send(res, 409, {
          detail: `dataset '${row.name}' is ${row.state}; nothing to ${match[3]}`,
        });
      }
      row.state = match[3] === "suspend" ? "suspended" : "active";
      // The server answers the name and the new state, not the row (#1354).
      return send(res, 200, { name: row.name, state: row.state });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)$/.exec(path)) && req.method === "GET") {
      const org = state.orgs[match[1]];
      if (!org) return send(res, 404, { detail: "not found" });
      if (org.state === "provisioning") {
        const left = (state.pollsUntilActive[org.name] ?? 0) - 1;
        state.pollsUntilActive[org.name] = left;
        if (left <= 0) {
          org.state = "active";
          // The real activate step takes the default dataset along with the org.
          for (const row of state.datasets[org.name] ?? []) {
            if (row.name === "default" && row.state === "provisioning") row.state = "active";
          }
          const provision = (state.jobs[org.name] ?? []).find((job) => job.kind === "provision");
          if (provision) {
            provision.state = "succeeded";
          }
        }
      }
      return send(res, 200, org);
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/api-keys$/.exec(path)) && req.method === "GET") {
      if (!state.orgs[match[1]]) return send(res, 404, { detail: "not found" });
      // `{keys}` — the real `list_keys` wraps (envelope ledger: wrapped/keys).
      const keys = [...(state.apiKeys[match[1]] ?? [])].sort((a, b) =>
        b.created_at.localeCompare(a.created_at),
      );
      return send(res, 200, { keys });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/api-keys$/.exec(path)) && req.method === "POST") {
      if (!state.orgs[match[1]]) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      const role = String(body.role ?? "viewer");
      if (!["viewer", "steward", "admin"].includes(role)) {
        return send(res, 422, { detail: `invalid role '${role}'` });
      }
      const list = (state.apiKeys[match[1]] ??= []);
      // The provisioning flow (admin.ts) mints once per role and asserts these
      // exact ids, so the first key of a role keeps the old deterministic id.
      const taken = list.some((k) => k.id === `mock-${match[1]}-${role}`);
      const id = taken
        ? `mock-${match[1]}-${role}-${String(list.length)}`
        : `mock-${match[1]}-${role}`;
      const now = new Date().toISOString();
      list.push({
        id,
        org_id: `uuid-${match[1]}`,
        role,
        created_at: now,
        revoked_at: null,
        updated_at: now,
      });
      // The plaintext is unique per key and never equals a fixture's stored
      // service credential (`erk_mock_<role>_secret_<org>`), so the page
      // under test shows a key that is not the app's own.
      return send(res, 201, { id, key: `erk_${id}_minted`, role });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/api-keys\/([^/]+)$/.exec(path)) &&
      req.method === "DELETE"
    ) {
      const key = (state.apiKeys[match[1]] ?? []).find(
        (k) => k.id === decodeURIComponent(match[2]),
      );
      if (!key || key.revoked_at !== null) return send(res, 200, { revoked: false });
      key.revoked_at = new Date().toISOString();
      key.updated_at = key.revoked_at;
      return send(res, 200, { revoked: true });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/metrics$/.exec(path)) &&
      req.method === "GET"
    ) {
      const metrics = state.metrics[match[1]];
      return metrics ? send(res, 200, metrics) : send(res, 503, { detail: "lake unavailable" });
    }
    // The shape of the resolved corpus (`GET …/distributions`, #1523), in the
    // server's `Distributions` shape and derived from the org's own metrics so
    // the two can never disagree: the sizes hold exactly `entities` entities,
    // `duplicate_groups` of them with more than one record, holding
    // `records_in_duplicate_groups` records. An org without metrics has an
    // unreadable lake here too.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/distributions$/.exec(path)) &&
      req.method === "GET"
    ) {
      const m = state.metrics[match[1]];
      if (!m) return send(res, 503, { detail: "lake unavailable" });
      return send(res, 200, mockDistributions(m));
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/data-quality$/.exec(path)) &&
      req.method === "GET"
    ) {
      const m = state.metrics[match[1]];
      if (!m) return send(res, 503, { detail: "lake unavailable" });
      const dupRate = m.records > 0 ? m.records_in_duplicate_groups / m.records : 0;
      return send(res, 200, {
        dq_score: 0.88,
        completeness: {
          overall: 0.86,
          by_attribute: {
            given_name: 0.99,
            family_name: 0.98,
            email: 0.82,
            phone_e164: 0.74,
            addr_number: 0.6,
            addr_street: 0.88,
            addr_unit: 0.2,
            addr_city: 0.9,
            addr_region: 0.9,
            addr_postal: 0.87,
            birth_date: 0.55,
          },
        },
        junk_rate: 0.04,
        stale_rate: 0.12,
        duplicate_rate: dupRate,
        records: m.records,
        entities: m.entities,
        stale_days: Number(url.searchParams.get("stale_days") ?? 365),
        snapshot: m.snapshot ?? 1,
      });
    }
    // ---- labelling (E10b's surface, built in E10c-2) -----------------------
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/labeling\/next$/.exec(path)) &&
      req.method === "GET"
    ) {
      const org = match[1];
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      const threshold = 0.95;
      const bandMin = Number(url.searchParams.get("min") ?? 0.7);
      const bandMax = Number(url.searchParams.get("max") ?? 1);
      const limit = Number(url.searchParams.get("limit") ?? 25);
      const labelled = new Set(
        (state.labels[org] ?? []).map((l) => `${l.rec_a_key}|${l.rec_b_key}`),
      );
      // Ordered by distance from the threshold, like `uncertain_page`: the
      // pair the model is least sure about comes first.
      // Lower key FIRST, because that is how match_scores stores a pair and how
      // the label upsert canonicalises it. A fixture in the other order makes
      // the exclusion below silently never fire: the queue would keep offering
      // a pair that had already been labelled, and the real server would not.
      const all = Array.from({ length: 8 }, (_, i) => ({
        rec_a_key: `billing:L-${String(200 + i)}`,
        rec_b_key: `crm:L-${String(100 + i)}`,
        match_probability: Number((0.94 - i * 0.03).toFixed(3)),
        model_version: "v0001",
        evidence: { gamma_email: 1, mw_email: 1.4, match_weight: 0.9 },
        run_id: "01jm0000000000000000000002",
        scored_at: "2026-09-24T06:01:00Z",
      }));
      const items = all
        .filter((p) => p.match_probability >= bandMin && p.match_probability <= bandMax)
        .filter((p) => !labelled.has(`${p.rec_a_key}|${p.rec_b_key}`))
        .slice(0, limit);
      const rows = state.labels[org] ?? [];
      const count = (f) => rows.filter(f).length;
      return send(res, 200, {
        items,
        snapshot: state.metrics[org]?.snapshot ?? 1,
        threshold,
        band: { min: bandMin, max: bandMax },
        coverage: {
          total: rows.length,
          matches: count((l) => l.verdict === "match"),
          non_matches: count((l) => l.verdict === "no_match"),
          by_origin: {
            human: count((l) => l.origin === "human"),
            reviewer: count((l) => l.origin === "reviewer"),
            llm: count((l) => l.origin === "llm"),
          },
        },
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/labels$/.exec(path)) &&
      req.method === "POST"
    ) {
      const org = match[1];
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      if (body.verdict !== "match" && body.verdict !== "no_match") {
        return send(res, 422, { detail: "verdict must be match or no_match" });
      }
      // Canonical order, lower key first — the order match_scores stores a pair
      // in. A label kept as given would describe a pair nothing ever scored.
      const [a, b] = [String(body.rec_a_key), String(body.rec_b_key)].sort();
      const rows = (state.labels[org] ??= []);
      const existing = rows.find((l) => l.rec_a_key === a && l.rec_b_key === b);
      const row = {
        id: existing?.id ?? `01jmlabel${String(rows.length + 1).padStart(17, "0")}`,
        org_id: `uuid-${org}`,
        dataset_id: `uuid-${org}-default`,
        rec_a_key: a,
        rec_b_key: b,
        verdict: body.verdict,
        origin: "human",
        labeled_by: "steward@acme.dev",
        model_version: body.model_version ?? null,
        score_at_label: body.score_at_label ?? null,
        note: body.note ?? null,
        created_at: existing?.created_at ?? "2026-09-24T07:00:00Z",
        updated_at: "2026-09-24T07:00:00Z",
      };
      // Upsert, never append: two contradictory rows for one pair would make
      // the training set ambiguous with no principled way to choose.
      if (existing) {
        Object.assign(existing, row);
      } else {
        rows.push(row);
      }
      return send(res, 201, row);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/labels$/.exec(path)) &&
      req.method === "GET"
    ) {
      const org = match[1];
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      return send(res, 200, { labels: [...(state.labels[org] ?? [])].reverse() });
    }
    // ---- tags (O5) ---------------------------------------------------------
    if ((match = /^\/v1\/orgs\/([^/]+)\/tags$/.exec(path)) && req.method === "GET") {
      const org = match[1];
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      const live = (state.tags[org] ?? []).filter((t) => t.active);
      const kind = url.searchParams.get("subject_type");
      const id = url.searchParams.get("subject_id");
      if ((kind === null) !== (id === null)) {
        return send(res, 422, { detail: "subject_type and subject_id must be given together" });
      }
      if (kind !== null && id !== null) {
        const ids = new Set(
          (state.taggings[org] ?? [])
            .filter((g) => g.subject_type === kind && g.subject_id === id)
            .map((g) => g.tag_id),
        );
        return send(res, 200, {
          tags: live.filter((t) => ids.has(t.id)).sort((a, b) => a.name.localeCompare(b.name)),
        });
      }
      return send(res, 200, { tags: [...live].sort((a, b) => a.name.localeCompare(b.name)) });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/tags$/.exec(path)) && req.method === "POST") {
      const org = match[1];
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      const name = String(body.name ?? "").trim();
      if (name === "") return send(res, 422, { detail: "name is required" });
      // The platform's reserved names, refused case-insensitively like
      // upstream: a user tag can never squat on what the system will write.
      if (["merge", "manual_merge", "unmatch", "link", "split"].includes(name.toLowerCase())) {
        return send(res, 422, { detail: `"${name}" is reserved for a tag the platform writes` });
      }
      const rows = (state.tags[org] ??= []);
      // The partial unique index is on ACTIVE rows only, so a retired tag's
      // name is free again — the behaviour the pg test pins.
      if (rows.some((t) => t.active && t.name === name)) {
        return send(res, 409, { detail: `a tag named "${name}" already exists` });
      }
      const row = {
        id: `01jmtag${String(rows.length + 1).padStart(19, "0")}`,
        org_id: `uuid-${org}`,
        name,
        description: body.description ?? null,
        kind: "user",
        apply_min_role: body.apply_min_role ?? null,
        active: true,
        created_by: "steward@acme.dev",
        created_at: "2026-09-24T07:00:00Z",
        updated_at: "2026-09-24T07:00:00Z",
      };
      rows.push(row);
      return send(res, 201, row);
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/tags\/([^/]+)$/.exec(path)) && req.method === "DELETE") {
      const org = match[1];
      const tag = (state.tags[org] ?? []).find((t) => t.id === match[2] && t.active);
      if (!tag) return send(res, 404, { detail: "no such tag" });
      // SOFT: the taggings survive, and the tag stops being offered.
      tag.active = false;
      return send(res, 200, { retired: true });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/tags\/([^/]+)\/(apply|unapply)$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      const [, org, tagId, verb] = match;
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      if (body.subject_type !== "entity" && body.subject_type !== "review") {
        return send(res, 422, { detail: "subject_type must be one of [entity, review]" });
      }
      const rows = (state.taggings[org] ??= []);
      const at = rows.findIndex(
        (g) =>
          g.tag_id === tagId &&
          g.subject_type === body.subject_type &&
          g.subject_id === body.subject_id,
      );
      if (verb === "apply") {
        const tag = (state.tags[org] ?? []).find((t) => t.id === tagId && t.active);
        if (!tag) return send(res, 404, { detail: "no such tag" });
        // Idempotent: the same tag twice is the same fact, so no second row.
        if (at === -1) {
          rows.push({
            id: `01jmtagging${String(rows.length + 1).padStart(15, "0")}`,
            org_id: `uuid-${org}`,
            tag_id: tagId,
            subject_type: body.subject_type,
            subject_id: body.subject_id,
            created_by: "steward@acme.dev",
            created_at: "2026-09-24T07:00:00Z",
            updated_at: "2026-09-24T07:00:00Z",
          });
        }
        return send(res, 200, { applied: true });
      }
      if (at === -1) {
        return send(res, 404, { detail: "that tag is not applied to that subject" });
      }
      rows.splice(at, 1);
      return send(res, 200, { removed: true });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/tags\/([^/]+)\/subjects$/.exec(path)) &&
      req.method === "GET"
    ) {
      const org = match[1];
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      const kind = url.searchParams.get("subject_type");
      const subjects = (state.taggings[org] ?? [])
        .filter((g) => g.tag_id === match[2])
        .filter((g) => kind === null || g.subject_type === kind);
      return send(res, 200, { subjects });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/taggings$/.exec(path)) &&
      req.method === "GET"
    ) {
      const org = match[1];
      if (!state.orgs[org]) return send(res, 404, { detail: "not found" });
      const kind = url.searchParams.get("subject_type");
      // Required upstream rather than defaulted — a missing kind would read
      // as "everything", so the mirror refuses it the same way.
      if (kind === null) {
        return send(res, 422, { detail: "subject_type is required" });
      }
      // The mock collapses datasets (its apply route ignores the slug too),
      // so the bulk read is the org's taggings of the asked kind.
      const taggings = (state.taggings[org] ?? []).filter((g) => g.subject_type === kind);
      return send(res, 200, { taggings, truncated: false });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/records$/.exec(path)) &&
      req.method === "GET"
    ) {
      if (!state.orgs[match[1]]) return send(res, 404, { detail: "not found" });
      const keys = url.searchParams.getAll("key");
      if (keys.length === 0) return send(res, 422, { detail: "at least one key is required" });
      return send(res, 200, {
        // Sorted by key, like the real snapshot-pinned read.
        items: keys
          .filter((key) => !key.startsWith("gone:"))
          .sort()
          .map(sourceRecord),
        snapshot: state.metrics[match[1]]?.snapshot ?? 1,
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/golden-records$/.exec(path)) &&
      req.method === "GET"
    ) {
      const rows = state.golden[match[1]];
      if (!rows) return send(res, 503, { detail: "lake unavailable" });
      const q = (url.searchParams.get("q") ?? "").toLowerCase();
      const limit = Math.min(Number(url.searchParams.get("limit") ?? 50), 200);
      const cursor = url.searchParams.get("cursor");
      let filtered = rows;
      if (q) {
        // The person fields and the account fields both feed the search: account
        // rows carry company_name/domain (and no given_name), person rows the
        // reverse, so one filter serves either projection.
        filtered = rows.filter((row) =>
          [row.given_name, row.family_name, row.email, row.company_name, row.domain].some((value) =>
            String(value ?? "")
              .toLowerCase()
              .includes(q),
          ),
        );
      }
      let snapshot = state.metrics[match[1]]?.snapshot ?? 1;
      if (cursor) {
        try {
          const decoded = decodeCursor(cursor);
          snapshot = decoded.s;
          filtered = filtered.filter((row) => row.id > decoded.k);
        } catch {
          return send(res, 422, { detail: "invalid cursor" });
        }
      }
      const items = filtered.slice(0, limit);
      const next_cursor =
        filtered.length > limit ? encodeCursor(snapshot, items[items.length - 1].id) : null;
      // The data lane is binary Arrow IPC (like the real er-server). Pick the
      // projection from the org's rows: account rows carry company_name, person
      // rows do not; an empty lake defaults to the person projection.
      const isAccount = rows.length > 0 && rows[0].company_name !== undefined;
      const bytes = isAccount ? encodeAccountGolden(items) : encodePersonGolden(items);
      return sendArrow(res, bytes, snapshot, next_cursor);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/golden-records\/([^/]+)$/.exec(path)) &&
      req.method === "GET"
    ) {
      const detail = entityDetail(match[1], match[2]);
      return detail ? send(res, 200, detail) : send(res, 404, { detail: "not found" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/mass-update$/.exec(path)) &&
      req.method === "POST"
    ) {
      return send(res, 200, {
        status: "staged",
        action_ids: ["mock-override"],
        apply_job: "mock-mass-update-job",
      });
    }
    // Record overlays + verification flags: protect (pin master) / unprotect,
    // suppress / unsuppress, delete / undelete, verify / unverify — staged like
    // the real steward path. The read-path effects are exercised by the Rust
    // e2e; here we just confirm the staged acknowledgement the UI reports.
    if (
      (match =
        /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/records\/(protect|unprotect|suppress|unsuppress|delete|undelete|verify|unverify)$/.exec(
          path,
        )) &&
      req.method === "POST"
    ) {
      // Both body shapes, and the real batch response (O6). ONE `apply_job`
      // however many records came in — that is the property the endpoint exists
      // for, so a mock that invented one job per record would let a client loop
      // look correct here and queue N full correction passes in production.
      const body = await readBody(req);
      const keys = [
        ...(Array.isArray(body.record_keys) ? body.record_keys.map(String) : []),
        ...(body.record_key ? [String(body.record_key)] : []),
      ].filter((k, i, all) => k.trim() !== "" && all.indexOf(k) === i);
      if (keys.length === 0) {
        return send(res, 422, {
          detail: "record_key or a non-empty record_keys is required",
        });
      }
      if (keys.length > 2000) {
        return send(res, 422, {
          detail: `${keys.length} records requested; at most 2000 per call — split the batch`,
        });
      }
      const actionIds = keys.map((_, i) => `mock-${match[2]}-${String(i)}`);
      return send(res, 201, {
        status: "staged",
        action_id: actionIds[0],
        action_ids: actionIds,
        count: keys.length,
        pending_until_next_reconcile: false,
        apply_job: `mock-${match[2]}-job`,
      });
    }
    // Unmatch (2.9): the never-star, staged like the real path — one record in,
    // a staged acknowledgement out. The reconcile effect (the record leaves the
    // group and stays out) is the Rust e2e's job.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/records\/unmatch$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      const key = String(body.record_key ?? "").trim();
      if (key === "") {
        return send(res, 422, { detail: "record_key is required" });
      }
      return send(res, 200, {
        status: "applied",
        entity_id: "mock-entity",
        pairs: 1,
        action_ids: ["mock-unmatch-0"],
        apply_job: "mock-unmatch-job",
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/runs$/.exec(path)) &&
      req.method === "GET"
    ) {
      return send(res, 200, state.runs[match[1]] ?? []);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/jobs$/.exec(path)) &&
      req.method === "POST"
    ) {
      const org = state.orgs[match[1]];
      if (!org) return send(res, 404, { detail: "not found" });
      if (org.state !== "active") {
        return send(res, 409, {
          detail: `org is ${org.state}; jobs are accepted only when active`,
        });
      }
      const body = await readBody(req);
      const kind = String(body.kind ?? "");
      const job = {
        id: `01jmsubmit${String(Object.values(state.jobs).flat().length).padStart(4, "0")}`,
        org_id: match[1],
        kind,
        params: body.params ?? {},
        // Train completes instantly in the mock so onboarding advances on refetch.
        state: kind === "train" ? "succeeded" : "queued",
        priority: 0,
        idempotency_key: req.headers["idempotency-key"] ?? null,
        run_id: null,
        attempt: kind === "train" ? 1 : 0,
        max_attempts: 3,
        error_class: null,
        error_detail: null,
        ...jobTimestamps(),
      };
      (state.jobs[match[1]] ??= []).unshift(job);
      // In a watch org the job runs, one task per ledger poll (WATCH_ORGS).
      if (WATCH_ORGS.has(match[1]) && kind !== "train") {
        state.advancing[job.id] = -1;
        // An apply job drains the staged steward queue when it succeeds.
        if (kind === "apply_corrections") {
          const org = match[1];
          state.pendingApplies[job.id] = () => {
            state.stagedCount[org] = 0;
          };
        }
        // A first-run org's first full run lands its first results (#1350).
        if (kind === "run_all_full" && FIRST_RUN_ORGS.includes(match[1])) {
          const org = match[1];
          state.pendingApplies[job.id] = (id) => {
            state.metrics[org] = { ...FIRST_RESULTS, snapshot: 2 };
            state.runs[org] = [firstRun(id)];
          };
        }
      }
      return send(res, 202, job);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/jobs$/.exec(path)) &&
      req.method === "GET"
    ) {
      const limit = Number(url.searchParams.get("limit") ?? 50);
      const wanted = url.searchParams.get("state");
      // `{ jobs: [...] }`, matching er-server, which wraps every list response.
      // This mock returned a bare array until the full-stack tier was revived
      // and showed the BFF route passing the real object through to a UI that
      // expected an array — the mock's unfaithfulness is what hid it.
      //
      // `state` is filtered here for the same reason: the real handler honours
      // it now, and a mock that ignores a parameter the server respects is how
      // the next one of these hides.
      const rows = (state.jobs[match[1]] ?? []).filter(
        (job) => wanted === null || job.state === wanted,
      );
      return send(res, 200, { jobs: rows.slice(0, limit) });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/jobs\/([^/:]+)$/.exec(path)) &&
      req.method === "GET"
    ) {
      const job = (state.jobs[match[1]] ?? []).find((row) => row.id === match[2]);
      return job ? send(res, 200, job) : send(res, 404, { detail: "not found" });
    }
    // What one run changed (`GET …/runs/{run_id}/entity-events`, #1523): a
    // keyset page of the entity events the run emitted, by `seq`. A reconciling
    // run that finished reports, in `finish`'s output, 3 created, 2
    // member_added and 1 merged (`mockReport`); this serves those same six,
    // on the org's own golden records so each links somewhere real, followed
    // by any event a journey wrote for that run. Filtered by `event_type` and
    // paged by `limit`/`cursor`, as the server does.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/runs\/([^/]+)\/entity-events$/.exec(
        path,
      )) &&
      req.method === "GET"
    ) {
      const [, org, runId] = match;
      const job = (state.jobs[org] ?? []).find((row) => row.id === runId || row.run_id === runId);
      if (!job) return send(res, 404, { detail: "no such run" });
      const ids = (state.golden[org] ?? []).map((row) => row.id);
      const entity = (index) => ids[index % Math.max(ids.length, 1)] ?? `E-${String(1042 + index)}`;
      const at = "2026-01-01 00:03:12";
      const reconciles = MOCK_STAGES[job.kind]?.includes("reconcile") && job.state === "succeeded";
      const fixture = reconciles
        ? [
            {
              event_type: "created",
              entity_id: entity(0),
              details: { member_keys: ["crm:7", "billing:7"] },
            },
            { event_type: "created", entity_id: entity(1), details: { member_keys: ["crm:8"] } },
            {
              event_type: "created",
              entity_id: entity(2),
              details: { member_keys: ["erp:9", "crm:9"] },
            },
            {
              event_type: "member_added",
              entity_id: entity(3),
              details: { member_keys: ["billing:3"] },
            },
            {
              event_type: "member_added",
              entity_id: entity(4),
              details: { member_keys: ["erp:4"] },
            },
            {
              event_type: "merged",
              entity_id: entity(5),
              details: { member_keys: ["crm:5"], merged_into: entity(3) },
            },
          ]
        : [];
      const written = Object.values(state.entityEvents)
        .flat()
        .filter((event) => event.run_id === runId);
      const all = [...fixture, ...written].map((event, index) => ({
        id: event.id ?? `01jmrunevent${runId.slice(-6)}${String(index).padStart(4, "0")}`,
        seq: index + 1,
        run_id: runId,
        entity_id: event.entity_id ?? entity(index),
        event_type: event.event_type,
        details: event.details ?? {},
        occurred_at: at,
      }));
      const eventType = url.searchParams.get("event_type");
      const after = Number(url.searchParams.get("cursor") ?? "0") || 0;
      const limit = Math.min(
        Math.max(Number(url.searchParams.get("limit") ?? "100") || 100, 1),
        200,
      );
      const matching = all.filter(
        (event) => event.seq > after && (eventType === null || event.event_type === eventType),
      );
      const items = matching.slice(0, limit);
      return send(res, 200, {
        items,
        next_cursor: matching.length > limit ? String(items.at(-1)?.seq ?? after) : null,
        run_id: runId,
        snapshot: 12,
      });
    }
    // The org's AI switch (#1613), in the server's `AiSettingsOut` shape. An
    // org that never chose inherits — on, no model, `configured: false` — and
    // a PUT replaces the whole choice, as the real handler does.
    // er-server's AI meter (#1696): the calls it made, summed per purpose. One
    // AI review job's worth, an abstention among them, so the usage panel has
    // a server-metered row beside the web app's own.
    if ((match = /^\/v1\/orgs\/([^/]+)\/ai-usage$/.exec(path)) && req.method === "GET") {
      const days = Number(url.searchParams.get("days") ?? "30");
      return send(res, 200, {
        days,
        since: new Date(Date.now() - days * 86_400_000).toISOString(),
        rows: [{ purpose: "review_adjudicate", calls: 4, abstentions: 1, tokens: 3200 }],
      });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/ai-settings$/.exec(path)) && req.method === "GET") {
      return send(
        res,
        200,
        state.aiSettings[match[1]] ?? {
          enabled: true,
          model: null,
          own_key: false,
          configured: false,
          updated_by: null,
          updated_at: null,
        },
      );
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/ai-settings$/.exec(path)) && req.method === "PUT") {
      const body = await readBody(req);
      if (typeof body.enabled !== "boolean") {
        return send(res, 422, { detail: "enabled is required" });
      }
      const model = typeof body.model === "string" ? body.model.trim() : null;
      state.aiSettings[match[1]] = {
        enabled: body.enabled,
        model: model === "" ? null : model,
        own_key: body.own_key === true,
        configured: true,
        updated_by: "user:mock",
        updated_at: new Date().toISOString(),
      };
      return send(res, 200, state.aiSettings[match[1]]);
    }
    // ---- a pair's recommendation (#1618), which the inbox's "Ask AI" asks
    // through since #1716: er-server reads the pair and asks the model. The
    // scripted answer is the one the web app's own call used to get.
    if (
      req.method === "POST" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/reviews\/([^/]+)\/recommend$/.exec(path))
    ) {
      const reviewId = decodeURIComponent(match[3]);
      return send(res, 200, {
        review_id: reviewId,
        rec_a_key: "crm:C-0902",
        rec_b_key: "billing:B-0902",
        match_probability: 0.81,
        verdict: "match",
        confidence: 0.86,
        reasoning: "Same email and the same phone; the addresses differ only by unit formatting.",
        abstention: null,
        model: "claude-opus-5-5",
      });
    }
    // Recorded header proposals for the wizard and founder-tour fixtures.
    if (
      req.method === "GET" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/sources$/.exec(path))
    ) {
      const [, org, ds] = match;
      const dataset = datasetsFor(state, org)?.find((row) => row.name === ds);
      const config = state.configs[org];
      if (!dataset || !config) return send(res, 404, { detail: "no published config" });
      const sources = Object.entries(parseYaml(config.yaml)?.sources ?? {}).map(
        ([name, source]) => ({
          name,
          priority_rank: source?.priority_rank ?? null,
          last_activation_id: [...state.sourceActivations.values()].find(
            (item) => item.org === org && item.ds === ds && item.receipt.source === name,
          )?.receipt.id,
        }),
      );
      const ranks = new Set(sources.map((source) => source.priority_rank));
      let next = 1;
      while (ranks.has(next)) next++;
      return send(res, 200, {
        config_version: dataset.active_config_version,
        sources,
        next_priority_rank: next,
      });
    }
    if (
      req.method === "GET" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/source-activations\/([^/]+)$/.exec(path))
    ) {
      const [, org, ds, id] = match;
      const accepted = [...state.sourceActivations.values()].find(
        (item) => item.org === org && item.ds === ds && item.receipt.id === id,
      );
      return accepted
        ? send(res, 200, activationReceipt(state, accepted))
        : send(res, 404, { detail: "source activation not found" });
    }
    if (
      req.method === "POST" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/source-activations$/.exec(path))
    ) {
      const [, org, ds] = match;
      const key = req.headers["idempotency-key"];
      if (!key) return send(res, 422, { detail: "Idempotency-Key is required" });
      const form = await new Response(req, {
        headers: { "content-type": req.headers["content-type"] },
      }).formData();
      const review = JSON.parse(form.get("review"));
      const file = form.get("file");
      if (!file?.size) return send(res, 422, { detail: "a sample file is required" });
      const request = createHash("sha256")
        .update(JSON.stringify(review))
        .update(Buffer.from(await file.arrayBuffer()))
        .digest("hex");
      const intent = JSON.stringify([org, ds, req.headers["x-acting-user"], key]);
      const previous = state.sourceActivations.get(intent);
      if (previous) {
        if (previous.request !== request)
          return send(res, 409, { detail: "This key names a different activation." });
        res.setHeader("Idempotent-Replayed", "true");
        return send(res, 202, activationReceipt(state, previous));
      }
      const dataset = datasetsFor(state, org)?.find((row) => row.name === ds);
      if (!dataset) return send(res, 404, { detail: "dataset not found" });
      if (review.base_version !== dataset.active_config_version)
        return send(res, 409, { detail: "The active configuration changed." });
      const draft = reviewedDraft(state, org, review);
      if (!draft) return send(res, 409, { detail: "a source with this name already exists" });
      const row = state.configVersions[org].find((version) => version.version === draft.version);
      Object.assign(row, { state: "published", tier: "C", published_at: "2026-09-27T12:05:00Z" });
      state.configs[org] = { ...row };
      dataset.active_config_version = row.version;
      const [train, rebuild] = publishJobs(state, org, row);
      const sample = sampleJob(state, org, review.name);
      const receipt = {
        id: `00000000-0000-7000-8000-${String(state.sourceActivations.size + 1).padStart(12, "0")}`,
        source: review.name,
        config_version: row.version,
        delivery_id: `mockdelivery-${review.name}`,
        train_job_id: train.id,
        train_state: train.state,
        rebuild_job_id: rebuild.id,
        rebuild_state: rebuild.state,
        sample_job_id: sample.id,
        sample_state: sample.state,
        run_id: sample.run_id,
      };
      state.sourceActivations.set(intent, { org, ds, request, receipt });
      return send(res, 202, receipt);
    }
    if (
      req.method === "POST" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/source-drafts$/.exec(path))
    ) {
      const [, org, ds] = match;
      const dataset = datasetsFor(state, org)?.find((row) => row.name === ds);
      if (!dataset) return send(res, 404, { detail: "dataset not found" });
      const body = await readBody(req);
      const draftKey = JSON.stringify([org, ds, req.headers["x-acting-user"], body]);
      if (state.sourceDrafts.has(draftKey)) return send(res, 200, state.sourceDrafts.get(draftKey));
      if (dataset.active_config_version !== body.base_version) {
        return send(res, 409, {
          detail: "The active configuration changed. Reload before saving.",
        });
      }
      const draft = reviewedDraft(state, org, body);
      if (!draft) return send(res, 409, { detail: "a source with this name already exists" });
      state.sourceDrafts.set(draftKey, draft);
      return send(res, 201, draft);
    }
    if (
      req.method === "POST" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/source-mapping$/.exec(path))
    ) {
      const [, org, ds] = match;
      const { columns } = await readBody(req);
      const account = ds === "accounts" || isAccountOrg(org);
      const tour = columns.includes("updated_at");
      const legacy = columns.includes("rec_no");
      // Each pair maps a canonical attribute to a column in the test file.
      const mappingPairs = account
        ? [
            ["company_name", tour ? "company_name" : "company"],
            ["domain", "website"],
            ["phone", "phone"],
            ["addr_street", "street"],
            ["addr_city", "city"],
            ["addr_region", "state"],
            ["addr_postal", tour ? "postal_code" : "zip"],
          ]
        : [
            ["given_name", tour ? "first_name" : "fname"],
            ["family_name", tour ? "last_name" : "lname"],
            ["email", tour ? "email" : "email_address"],
            ["phone", legacy ? "tel" : "phone"],
            ["address_line", tour ? "address" : "street_address"],
            ["addr_city", "city"],
            ["addr_region", "state"],
            ["addr_postal", tour ? "postal_code" : "zip"],
            ["birth_date", tour ? "birth_date" : "dob"],
          ];
      return send(res, 200, {
        entity_type: account ? "account" : "person",
        mappings: mappingPairs
          .filter(([, name]) => columns.includes(name))
          .map(([attribute, column]) => ({ attribute, column })),
        record_id_column:
          ["erp_id", "crm_id", "rec_no", "account_id", "contact_id"].find((name) =>
            columns.includes(name),
          ) ?? null,
        updated_at_column:
          ["updated_at", "last_modified"].find((name) => columns.includes(name)) ?? null,
      });
    }
    // ---- source analysis (#1614) ------------------------------------------
    // er-server's proposal for a source's key, change time, mapping and grain,
    // scripted from what the request carries — statistics and shapes, the
    // only things the real route sends a model. For a sample: the column whose
    // values are unique and code-shaped is the key, a date-parsing column
    // named like a change time is the change time, `fnm` and the email-shaped
    // column fill the gaps the name table leaves (the V8 fixture), and person
    // columns in an account dataset raise the grain warning. A delivered
    // source answers from a fixed profile.
    if (
      req.method === "POST" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/source-analysis$/.exec(path))
    ) {
      const [, org, ds] = match;
      const body = await readBody(req);
      const account = ds === "accounts" || isAccountOrg(org);
      const columns = Array.isArray(body.sample?.columns) ? body.sample.columns : [];
      if (typeof body.source !== "string" && columns.length === 0) {
        return send(res, 422, {
          detail:
            "name exactly one of `source` (a delivered source) or `sample` (statistics measured elsewhere)",
        });
      }
      const choice = (column, confidence, reason) => ({
        column,
        confidence,
        reason,
        basis: "model",
      });
      const keyColumn = columns.find(
        (c) =>
          c.distinct_ratio === 1 &&
          c.fill_rate === 1 &&
          (c.shapes ?? []).some((x) => x.includes("9")),
      );
      const changeColumn = columns.find(
        (c) => (c.parses_as_date ?? 0) >= 0.9 && /updated|modified|last_?mod|changed/i.test(c.name),
      );
      const mappings = [];
      if (columns.some((c) => c.name === "fnm")) {
        mappings.push({
          attribute: "given_name",
          column: "fnm",
          confidence: 0.86,
          reason: "short single-token values under a name-like header",
          basis: "model",
        });
      }
      const email = columns.find((c) => (c.shapes ?? []).some((x) => x.includes("@")));
      if (email && !account) {
        mappings.push({
          attribute: "email",
          column: email.name,
          confidence: 0.93,
          reason: "values are email-shaped (aaa@aaa.aaa)",
          basis: "model",
        });
      }
      const people = columns
        .map((c) => c.name)
        .filter((name) => /^(first_?name|last_?name|title|job_?title)$/i.test(name));
      const delivered = typeof body.source === "string";
      return send(res, 200, {
        source: delivered ? body.source : null,
        entity_type: account ? "account" : "person",
        profile_run_id: delivered ? "01JMOCKPROFILERUN000000001" : null,
        row_count: delivered ? 1200 : Number(body.sample?.row_count ?? 0),
        ai_status: "answered",
        ai_detail: null,
        model: "claude-opus-5-5",
        record_key: delivered
          ? [choice("crm_id", 0.97, "Every row has a value and 100% of them are distinct.")]
          : keyColumn
            ? [choice(keyColumn.name, 0.9, "Every row has a value and 100% of them are distinct.")]
            : [],
        updated_at: delivered
          ? [choice("last_modified", 0.85, "100% of its values parse as a date or time.")]
          : changeColumn
            ? [
                choice(
                  changeColumn.name,
                  0.85,
                  "Its values parse as dates, and the name reads like a change time.",
                ),
              ]
            : [],
        mappings: delivered
          ? [
              {
                attribute: "email",
                column: "email",
                confidence: 0.8,
                reason: "The column name matches the attribute.",
                basis: "profile",
              },
            ]
          : mappings,
        // A delivered source proposes the cleanup its frequent values call
        // for; the transform builder offers it (#1698).
        cleanup:
          email || delivered
            ? [{ attribute: "email", rule: { op: "lower" }, reason: "Letter case varies." }]
            : [],
        grain:
          account && people.length > 0
            ? [
                {
                  code: "finer_grain",
                  message:
                    "This dataset resolves to one golden record per account, but this source carries person columns: it may hold one row per contact.",
                  evidence: people,
                  confidence: 0.8,
                  basis: "profile",
                },
              ]
            : [],
        findings: [],
      });
    }

    // The model's judgements (#1613), in the server's `AiAdjudicationPage`
    // shape: narrowed by `outcome` and by repeated `review_id`, newest first.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/ai-adjudications$/.exec(path)) &&
      req.method === "GET"
    ) {
      const outcome = url.searchParams.get("outcome");
      const ids = url.searchParams.getAll("review_id");
      const items = (state.aiAdjudications[match[1]] ?? []).filter(
        (item) =>
          (outcome === null || item.outcome === outcome) &&
          (ids.length === 0 || ids.includes(item.review_id)),
      );
      return send(res, 200, { items, next_cursor: null });
    }
    // Undo one AI decision (#1613): stage the retraction and the reopen, record
    // who undid it. 404 with no standing decision, 409 when already undone.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/reviews\/([^/:]+)\/undo-ai$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      const item = (state.aiAdjudications[match[1]] ?? []).find(
        (candidate) => candidate.review_id === match[2] && candidate.outcome === "decided",
      );
      if (!item) return send(res, 404, { detail: "the model made no decision on this review" });
      if (item.overridden_at !== null) {
        return send(res, 409, { detail: "the model's decision was already undone" });
      }
      item.overridden_by = "user:steward@acme.dev";
      item.overridden_at = new Date().toISOString();
      return send(res, 200, {
        status: "staged",
        action_ids: [`act-retract-${item.review_id}`, `act-reopen-${item.review_id}`],
        apply_job: `job-undo-${item.review_id}`,
      });
    }
    // Connected records against the record allowance (`GET /v1/orgs/{org}/usage`,
    // #518, #1522), in the server's `OrgUsage` shape. Every fixture org is
    // unlimited, so no dashboard grows an allowance nudge; the over-allowance
    // and refusing states are exercised by stubbing the BFF route in the specs
    // and by the component tests.
    // The allowance route (#1651), shaped as `AllowanceSet`: `{plan:"free"}`
    // alone sets the free plan (200 records, no buffer); `{record_allowance}`
    // alone sets an operator allowance and clears the plan; both is a 422.
    if ((match = /^\/v1\/orgs\/([^/]+)\/allowance$/.exec(path)) && req.method === "PATCH") {
      if (!state.orgs[match[1]]) return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      const hasPlan = Object.hasOwn(body, "plan");
      const hasAllowance = Object.hasOwn(body, "record_allowance");
      if (hasPlan === hasAllowance) {
        return send(res, 422, { detail: "send either plan or record_allowance" });
      }
      if (hasPlan && body.plan !== "free") return send(res, 422, { detail: "unknown plan" });
      state.allowances[match[1]] = hasPlan
        ? { plan: "free", record_allowance: 200 }
        : { plan: null, record_allowance: body.record_allowance ?? null };
      return send(res, 200, { name: match[1], ...state.allowances[match[1]] });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/usage$/.exec(path)) && req.method === "GET") {
      const set = state.allowances[match[1]];
      // A freshly provisioned org holds nothing yet; the fixtures hold 812.
      const records = set ? 0 : 812;
      const allowance = set?.record_allowance ?? null;
      // The free plan has no buffer; an operator allowance gets 10%.
      const limit =
        allowance === null ? null : set?.plan === "free" ? allowance : Math.floor(allowance * 1.1);
      return send(res, 200, {
        unit: "records",
        records,
        plan: set?.plan ?? null,
        allowance,
        remaining: allowance === null ? null : Math.max(allowance - records, 0),
        over_allowance: allowance !== null && records > allowance,
        limit,
        at_limit: limit !== null && records >= limit,
        exempt: 0,
        datasets: [{ name: "default", records, sample: false, snapshot: set ? 0 : 12 }],
      });
    }
    // The task ledger: one row per task per try (batch-orchestration-design
    // §4.2). Derived from the job rather than stored, so a mock job always has
    // a coherent ledger: the stages of its kind, with everything before the
    // job's own state settled and the rest pending.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/jobs\/([^/:]+)\/tasks$/.exec(path)) &&
      req.method === "GET"
    ) {
      const job = (state.jobs[match[1]] ?? []).find((row) => row.id === match[2]);
      if (!job) return send(res, 404, { detail: "not found" });
      // A watch-org job moves one task per poll: planned (running at its first
      // task) on the first read, done after the last. The job row moves with
      // it, so the job and its ledger never disagree.
      const stages = MOCK_STAGES[job.kind] ?? [];
      const at = state.advancing[job.id];
      if (typeof at === "number" && (job.state === "queued" || job.state === "running")) {
        state.advancing[job.id] = Math.min(at + 1, stages.length);
        job.state = state.advancing[job.id] >= stages.length ? "succeeded" : "running";
        job.run_id = job.id;
        job.attempt = 1;
        // A run marked to fail ends failed at its last task, with the reason
        // and class a real engine failure reports (#1406).
        if (job.state === "succeeded" && state.failing.has(job.id)) {
          job.state = "failed";
          job.error_class = "engine";
          job.error_detail =
            "standardize: column 'phone' has 0 parseable values in source 'meridian_sample'";
        }
        // A steward write's apply job: its change lands when the job does.
        const apply = state.pendingApplies[job.id];
        if (job.state === "succeeded" && apply) {
          apply(job.id);
          delete state.pendingApplies[job.id];
        }
      }
      return send(res, 200, { tasks: mockTasks(job, state.clearedFrom, state.advancing) });
    }
    if (
      (match =
        /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/jobs\/([^/:]+)\/tasks\/([^/]+)\/clear$/.exec(
          path,
        )) &&
      req.method === "POST"
    ) {
      const job = (state.jobs[match[1]] ?? []).find((row) => row.id === match[2]);
      if (!job) return send(res, 404, { detail: "not found" });
      const stages = MOCK_STAGES[job.kind];
      if (!stages) return send(res, 409, { detail: "this kind has no compiled graph" });
      const from = stages.indexOf(match[3]);
      if (from < 0) {
        return send(res, 404, { detail: `'${match[3]}' is not a task of kind '${job.kind}'` });
      }
      if (job.state === "canceling") {
        return send(res, 409, {
          detail: "the job is canceling; a clear under a cancel is refused",
        });
      }
      // The closure is the SERVER's: this task plus everything after it. The
      // mock's graphs are linear, so a suffix is the honest answer here.
      const cleared = stages.slice(from);
      job.state = "running";
      job.error_class = null;
      state.clearedFrom[job.id] = match[3];
      return send(res, 202, {
        cleared,
        restarting: 0,
        rotated: 0,
        reset: cleared.length,
        reopened: true,
        demanded_upstream: [],
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/jobs\/([^/:]+):cancel$/.exec(path)) &&
      req.method === "POST"
    ) {
      const job = (state.jobs[match[1]] ?? []).find((row) => row.id === match[2]);
      if (!job || !["queued", "dispatching", "running", "retrying"].includes(job.state)) {
        return send(res, 409, { detail: "job is not cancelable" });
      }
      job.state = "canceled";
      // The server answers the whole job row (`Job`), not a fragment (#1354).
      return send(res, 200, { ...jobTimestamps(), ...job });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/jobs\/([^/:]+):resume$/.exec(path)) &&
      req.method === "POST"
    ) {
      const job = (state.jobs[match[1]] ?? []).find((row) => row.id === match[2]);
      if (!job || !["failed", "canceled"].includes(job.state)) {
        return send(res, 409, { detail: "job is not resumable" });
      }
      job.state = "queued";
      job.error_class = null;
      // `ResumeAccepted`: the job's id under `job_id`, and its state (#1354).
      return send(res, 200, { job_id: job.id, state: "queued" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/lead-conversions$/.exec(path)) &&
      req.method === "GET"
    ) {
      return send(res, 200, { items: state.leadConversions[match[1]] ?? [], next_cursor: null });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/lead-conversions\/decide$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      const to = body.decision === "approve" ? "approved" : "rejected";
      const results = (body.items ?? []).map((item) => {
        const row = (state.leadConversions[match[1]] ?? []).find((c) => c.id === item.id);
        if (!row)
          return {
            id: item.id,
            status: 404,
            preview_status: null,
            detail: "no such lead conversion",
          };
        if (row.fingerprint !== item.fingerprint || row.status !== "planned")
          return {
            id: item.id,
            status: 409,
            preview_status: null,
            detail: "the proposal changed since you saw it",
          };
        row.status = to;
        return { id: item.id, status: 200, preview_status: to, detail: null };
      });
      return send(res, 200, { results });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/lead-conversions\/apply$/.exec(path)) &&
      req.method === "POST"
    ) {
      return send(res, 202, { job_id: "job-convert", state: "queued" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/upsert-previews$/.exec(path)) &&
      req.method === "GET"
    ) {
      return send(res, 200, { items: state.upsertPreviews[match[1]] ?? [], next_cursor: null });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/upsert-previews\/decide$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      const to = body.decision === "approve" ? "approved" : "rejected";
      const results = (body.items ?? []).map((item) => {
        const row = (state.upsertPreviews[match[1]] ?? []).find((u) => u.id === item.id);
        if (!row)
          return {
            id: item.id,
            status: 404,
            preview_status: null,
            detail: "no such upsert preview",
          };
        if (row.fingerprint !== item.fingerprint || row.status !== "planned")
          return {
            id: item.id,
            status: 409,
            preview_status: null,
            detail: "the preview changed since you saw it",
          };
        row.status = to;
        return { id: item.id, status: 200, preview_status: to, detail: null };
      });
      return send(res, 200, { results });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/upsert-previews\/apply$/.exec(path)) &&
      req.method === "POST"
    ) {
      return send(res, 202, { job_id: "job-upsert", state: "queued" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/merge-previews$/.exec(path)) &&
      req.method === "GET"
    ) {
      const status = url.searchParams.get("status");
      const items = (state.mergePreviews[match[1]] ?? []).filter(
        (p) => !status || p.status === status,
      );
      return send(res, 200, { items, next_cursor: null });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/merge-previews\/decide$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      const to = body.decision === "approve" ? "approved" : "rejected";
      const results = (body.items ?? []).map((item) => {
        const row = (state.mergePreviews[match[1]] ?? []).find((p) => p.id === item.id);
        if (!row)
          return {
            id: item.id,
            status: 404,
            preview_status: null,
            detail: "no such merge preview",
          };
        if (row.fingerprint !== item.fingerprint)
          return {
            id: item.id,
            status: 409,
            preview_status: null,
            detail: "the preview changed since you saw it",
          };
        if (row.status !== "planned")
          return {
            id: item.id,
            status: 409,
            preview_status: null,
            detail: `the preview is ${row.status}`,
          };
        row.status = to;
        row.decided_by = "key:steward";
        return { id: item.id, status: 200, preview_status: to, detail: null };
      });
      return send(res, 200, { results });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/merge-previews\/(generate|apply)$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      return send(res, 202, { job_id: `job-${match[2]}`, state: "queued" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/merge-previews\/([^/]+)\/restore$/.exec(
        path,
      ))
    ) {
      const key = `${match[1]}:${match[2]}`;
      const apply = state.mergeApplies[key];
      if (!apply) return send(res, 404, { detail: "no applied merge for this preview" });
      if (req.method === "POST" && !state.mergeRestores[key]) {
        state.mergeRestores[key] = {
          status: "restoring",
          conflicts: [],
          detail: null,
          steps: [],
          related_records_reverted: false,
          job_id: "job-restore",
        };
      }
      const view = state.mergeRestores[key];
      if (!view) return send(res, 404, { detail: "this preview has no undo" });
      return send(res, req.method === "POST" ? 202 : 200, view);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/merge-previews\/([^/]+)$/.exec(path)) &&
      req.method === "GET"
    ) {
      const row = (state.mergePreviews[match[1]] ?? []).find((p) => p.id === match[2]);
      if (!row) return send(res, 404, { detail: "no such merge preview" });
      const victim = row.master_record_key.replace("crm:C-", "crm:C-9");
      return send(res, 200, {
        summary: row,
        proposal: {
          master_record_key: row.master_record_key,
          members: [
            {
              record_key: row.master_record_key,
              external_id: "003000000000001",
              system_modstamp: "2026-11-27T00:00:00Z",
              fields: { Email: "old@acme.test" },
            },
            {
              record_key: victim,
              external_id: "003000000000002",
              system_modstamp: "2026-11-27T00:00:00Z",
              fields: { Email: "new@acme.test" },
            },
          ],
        },
        field_changes: { Email: { before: "old@acme.test", after: "new@acme.test" } },
        related_counts: null,
        related_counts_state: "unavailable",
        decided_by: row.decided_by,
        decision_reason: row.decided_by?.startsWith("policy:")
          ? "auto-approval rule rule-1: score 0.997 >= 0.990"
          : null,
        history: [
          {
            from_status: null,
            to_status: "planned",
            fingerprint: row.fingerprint,
            actor: "job:gen",
            at: "2026-11-27T08:00:00Z",
          },
        ],
        apply: state.mergeApplies[`${match[1]}:${row.id}`] ?? null,
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/writeback\/auto-approval$/.exec(path))
    ) {
      const rules = (state.autoApprovals[match[1]] ??= []);
      if (req.method === "PUT") {
        const body = await readBody(req);
        const rule = {
          id: `rule-${String(rules.length + 1)}`,
          ...body,
          created_by: "key:admin",
          created_at: "2026-11-27T09:00:00Z",
        };
        const at = rules.findIndex(
          (r) => r.connection_id === body.connection_id && r.object === body.object,
        );
        if (at >= 0) rules[at] = rule;
        else rules.push(rule);
        return send(res, 200, rule);
      }
      return send(res, 200, { items: rules });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/reviews$/.exec(path)) &&
      req.method === "GET"
    ) {
      const limit = Number(url.searchParams.get("limit") ?? 50);
      const status = url.searchParams.get("status") ?? "open";
      const reason = url.searchParams.get("reason");
      const cursor = url.searchParams.get("cursor");
      const minProbability = url.searchParams.get("min_probability");
      const maxProbability = url.searchParams.get("max_probability");
      let rows = (state.reviews[match[1]] ?? []).filter((row) => row.status === status);
      if (reason) rows = rows.filter((row) => row.reason === reason);
      // The confidence band (O6). A row with NO probability is excluded by any
      // band — it is a structural contradiction, not a scored pair — and the
      // count of those is reported rather than left to be discovered.
      const banded = minProbability !== null || maxProbability !== null;
      const unscoredOpen = rows.filter((row) => row.match_probability === null).length;
      if (banded) {
        rows = rows.filter(
          (row) =>
            row.match_probability !== null &&
            (minProbability === null || row.match_probability >= Number(minProbability)) &&
            (maxProbability === null || row.match_probability <= Number(maxProbability)),
        );
      }
      if (cursor) {
        try {
          const decoded = decodeCursor(cursor);
          rows = rows.filter((row) => row.id > decoded.k);
        } catch {
          return send(res, 422, { detail: "invalid cursor" });
        }
      }
      const items = rows.slice(0, limit);
      const next_cursor =
        rows.length > limit ? encodeCursor(0, items[items.length - 1].review_id) : null;
      return send(res, 200, {
        items: items.map(withConfidence),
        next_cursor,
        unscored_hidden: banded ? unscoredOpen : 0,
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/reviews\/([^/:]+)$/.exec(path)) &&
      req.method === "GET"
    ) {
      const row = (state.reviews[match[1]] ?? []).find((r) => r.id === match[2]);
      return row ? send(res, 200, withConfidence(row)) : send(res, 404, { detail: "not found" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/reviews\/([^/:]+):resolve$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      const org = match[1];
      const row = (state.reviews[org] ?? []).find((r) => r.id === match[2]);
      if (!row || row.status !== "open") return send(res, 404, { detail: "not found" });
      const body = await readBody(req);
      row.status =
        body.resolution === "match"
          ? "resolved_match"
          : body.resolution === "no_match"
            ? "resolved_no_match"
            : "dismissed";
      state.metrics[org].open_reviews = Math.max(0, state.metrics[org].open_reviews - 1);
      // The server's answer (`resolve_review` -> `staged_response`): every
      // decision is a staged action, waiting for an apply job to drain it.
      // This mock used to answer `applied` two times in three, so the inbox's
      // chips mostly showed a state no real decision ever reaches.
      state.stagedCount[org] = (state.stagedCount[org] ?? 0) + 1;
      return send(res, 200, {
        status: "staged",
        action_id: `${row.id}-resolve`,
        pending_until_next_reconcile: false,
      });
    }
    // The merge dialog's group read (spec 2.8): the union of BOTH sides'
    // entity memberships. The merge-dev review's rec_a already sits in a
    // two-member entity, so the group is THREE records — rec_a, its entity
    // sibling (archive:G-1), then rec_b's singleton side. Every other org's
    // reviews are genuine two-singleton pairs.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/reviews\/([^/:]+)\/merge-group$/.exec(
        path,
      )) &&
      req.method === "GET"
    ) {
      const row = (state.reviews[match[1]] ?? []).find((r) => r.id === match[2]);
      if (!row) return send(res, 404, { detail: "not found" });
      if (!row.rec_a_key || !row.rec_b_key) {
        return send(res, 422, { detail: "this review is about an entity rather than a pair" });
      }
      const aId = `01jment${row.rec_a_key.replace(/[^0-9a-z]/gi, "").slice(-8)}a`;
      const bId = `01jment${row.rec_b_key.replace(/[^0-9a-z]/gi, "").slice(-8)}b`;
      const sibling = `archive:G-1`;
      const items =
        match[1] === "merge-dev"
          ? [
              { ...sourceRecord(row.rec_a_key), entity_id: aId },
              { ...sourceRecord(sibling), entity_id: aId },
              { ...sourceRecord(row.rec_b_key), entity_id: bId },
            ]
          : [
              { ...sourceRecord(row.rec_a_key), entity_id: aId },
              { ...sourceRecord(row.rec_b_key), entity_id: bId },
            ];
      return send(res, 200, { items, total: items.length, snapshot: 1 });
    }
    // The merge dialog's bundle (spec 2.8): staged together, and the named
    // review resolves as a match — which is what removes it from the inbox.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/merges$/.exec(path)) &&
      req.method === "POST"
    ) {
      const org = match[1];
      const body = await readBody(req);
      const records = Array.isArray(body.records) ? body.records : [];
      if (records.length < 2 || !records.includes(body.master)) {
        return send(res, 422, { detail: "records must be 2..=50 and include master" });
      }
      const action_ids = records
        .filter((key) => key !== body.master)
        .map((key) => `mock-assert-${key}`);
      action_ids.push("mock-protect");
      for (const override of body.overrides ?? [])
        action_ids.push(`mock-override-${override.attribute}`);
      if (body.review_id) {
        const row = (state.reviews[org] ?? []).find((r) => r.id === body.review_id);
        if (row && row.status === "open") {
          row.status = "resolved_match";
          state.metrics[org].open_reviews = Math.max(0, state.metrics[org].open_reviews - 1);
        }
        action_ids.push("mock-resolve");
      }
      // `apply_now` hands the batch to an apply job (`StagedBatchApplied`); a
      // review's merge stages deliberately and waits for the next run
      // (`StagedBatch`). This mock used to answer the second shape for both.
      if (body.apply_now === true) {
        const apply_job = registerApplyJob(org, (runId) => {
          applyMerge(
            org,
            body.master,
            records.filter((key) => key !== body.master),
            runId,
          );
        });
        return send(res, 200, { status: "staged", action_ids, apply_job });
      }
      state.stagedCount[org] = (state.stagedCount[org] ?? 0) + action_ids.length;
      return send(res, 200, { status: "staged", action_ids });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/reviews:bulk-resolve$/.exec(path)) &&
      req.method === "POST"
    ) {
      const org = match[1];
      const body = await readBody(req);
      const items = Array.isArray(body.items) ? body.items : [];
      for (const item of items) {
        const row = (state.reviews[org] ?? []).find((r) => r.id === item.review_id);
        if (row && row.status === "open") {
          row.status =
            item.resolution === "match"
              ? "resolved_match"
              : item.resolution === "no_match"
                ? "resolved_no_match"
                : "dismissed";
          state.metrics[org].open_reviews = Math.max(0, state.metrics[org].open_reviews - 1);
        }
      }
      // As the server answers (`bulk_resolve_reviews`): one staged action per
      // item, and with `apply_now` the job that applies them. It reports no
      // per-item outcome and no failure count; the mock used to invent both,
      // and the contract gate caught it (#1354). The job is a real one now.
      const action_ids = items.map((item) => `${String(item.review_id)}-resolve`);
      if (!body.apply_now) return send(res, 200, { status: "staged", action_ids });
      return send(res, 200, {
        status: "staged",
        action_ids,
        apply_job: registerApplyJob(org, () => undefined),
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/staged$/.exec(path)) &&
      req.method === "GET"
    ) {
      return send(res, 200, { pending_count: state.stagedCount[match[1]] ?? 0 });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/assertions$/.exec(path)) &&
      req.method === "GET"
    ) {
      const includeRetracted = url.searchParams.get("include_retracted") === "true";
      let rows = state.assertions[match[1]] ?? [];
      if (!includeRetracted) rows = rows.filter((row) => row.active);
      return send(res, 200, { items: rows, next_cursor: null });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/assertions$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      return send(res, 201, stageAssertion(match[1], body));
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/assertions:contradictions$/.exec(
        path,
      )) &&
      req.method === "GET"
    ) {
      return send(res, 200, { contradictions: state.contradictions[match[1]] ?? [] });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/assertions\/([^/:]+)$/.exec(path)) &&
      req.method === "DELETE"
    ) {
      const row = (state.assertions[match[1]] ?? []).find(
        (r) => r.assertion_id === match[2] && r.active,
      );
      if (!row) return send(res, 404, { detail: "not found" });
      row.active = false;
      row.retracted_by = "user:mock via key:mock";
      row.retracted_at = "2026-09-26T12:30:00Z";
      state.contradictions[match[1]] = [];
      return send(res, 200, {
        status: "applied",
        applied: "retract_assertion",
        assertion_id: row.assertion_id,
        pending_until_next_reconcile: true,
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/duplicates$/.exec(path)) &&
      req.method === "GET"
    ) {
      // Every third golden entity is a two-member group, matching entityDetail.
      const rows = (state.golden[match[1]] ?? []).filter((_, index) => index % 3 === 0);
      // Account orgs pair crm with vendors and preview company_name/domain; person
      // orgs pair crm with webforms and preview name+email — the same entity-switch
      // the real read API makes off the org's `entity_type`.
      const account = isAccountOrg(match[1]);
      // The filter bar's dimensions, honoured server-side exactly as the real
      // read does — a mock that ignored them would let a spec pass against a
      // UI whose filters do nothing.
      const intParam = (name) => {
        const raw = url.searchParams.get(name);
        return raw === null || raw === "" ? null : Number(raw);
      };
      const minMembers = intParam("min_members");
      const maxMembers = intParam("max_members");
      const minConfidence = intParam("min_confidence");
      const maxConfidence = intParam("max_confidence");
      const member = url.searchParams.get("member") ?? "";
      const matchedBy = url.searchParams.get("matched_by") ?? "";
      const matchedOn = url.searchParams.get("matched_on") ?? "";
      const verified = url.searchParams.get("verified");
      const tag = url.searchParams.get("tag") ?? "";
      const excludeTag = url.searchParams.get("exclude_tag") ?? "";
      // Tag names resolve to entity-id sets from the taggings fixture, the
      // same prequery the real handler runs against Postgres. An unknown name
      // is an empty set: include matches nothing, exclude forbids nothing.
      const tagSubjectIds = (name) => {
        if (name === "") return null;
        const found = (state.tags[match[1]] ?? []).find((t) => t.name === name && t.active);
        if (!found) return new Set();
        return new Set(
          (state.taggings[match[1]] ?? [])
            .filter((t) => t.tag_id === found.id && t.subject_type === "entity")
            .map((t) => t.subject_id),
        );
      };
      const includeIds = tagSubjectIds(tag);
      const excludeIds = tagSubjectIds(excludeTag);
      const allGroups = rows.map((row, index) => {
        const members = account
          ? [`crm:C-${String(5000 + index * 3)}`, `vendors:V-${String(7000 + index * 3)}`]
          : [`crm:C-${String(5000 + index * 3)}`, `webforms:W-${String(7000 + index * 3)}`];
        // One within-group edge, so both members attach at it and the
        // master-included average IS that edge — the same arithmetic the
        // server runs, or the UI is being tested against a fiction.
        const edge = 0.87 + (index % 3) * 0.04;
        const attachment = Math.floor(edge * 100);
        return {
          entity_id: row.id,
          member_count: 2,
          members,
          group_confidence: attachment,
          master_record_key: members[0],
          member_confidences: { [members[0]]: attachment, [members[1]]: attachment },
          // The evidence metadata the filter bar and matched-on column read.
          model_versions: ["model-v1"],
          matched_fields: index % 2 === 0 ? ["email", "family_name"] : ["given_name", "phone"],
          verified: false,
          ...(account
            ? { company_name: row.company_name, domain: row.domain }
            : { given_name: row.given_name, family_name: row.family_name, email: row.email }),
        };
      });
      const filtered = allGroups.filter((group) => {
        if (member !== "" && !group.members.includes(member)) return false;
        if (minMembers !== null && group.member_count < Math.max(minMembers, 2)) return false;
        if (maxMembers !== null && group.member_count > maxMembers) return false;
        if (minConfidence !== null && group.group_confidence < minConfidence) return false;
        if (maxConfidence !== null && group.group_confidence > maxConfidence) return false;
        if (matchedBy !== "" && !group.model_versions.includes(matchedBy)) return false;
        if (matchedOn !== "" && !group.matched_fields.includes(matchedOn)) return false;
        if (verified !== null && group.verified !== (verified === "true")) return false;
        if (includeIds !== null && !includeIds.has(group.entity_id)) return false;
        if (excludeIds !== null && excludeIds.has(group.entity_id)) return false;
        return true;
      });
      return send(res, 200, {
        items: filtered.slice(0, Number(url.searchParams.get("limit") ?? 50)),
        snapshot: account ? 12 : 42,
        next_cursor: null,
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/merge-plans$/.exec(path)) &&
      req.method === "GET"
    ) {
      const policy = url.searchParams.get("policy") ?? "most_attributes";
      const policies = [
        "most_attributes",
        "source_priority",
        "most_recent",
        "oldest",
        "most_complete",
      ];
      if (!policies.includes(policy)) {
        return send(res, 422, { detail: `policy must be one of ${policies.join(", ")}` });
      }
      // The same groups /duplicates reports, with a master elected from them.
      // Which member wins is what the policy decides, so the mock differs by
      // policy too -- a test that never sees the master change could not tell
      // the parameter was dropped on the way through.
      const account = isAccountOrg(match[1]);
      const rows = (state.golden[match[1]] ?? []).filter((_, index) => index % 3 === 0);
      const items = rows.map((row, index) => {
        const members = [
          `crm:C-${String(5000 + index * 3)}`,
          `webforms:W-${String(7000 + index * 3)}`,
        ];
        return {
          entity_id: row.id,
          master_key: policy === "most_recent" ? members[1] : members[0],
          member_count: members.length,
          member_records: members,
          // The group confidence the duplicates view reports for this same
          // group — one number, one projection, whichever surface asks.
          group_confidence: Math.floor((0.87 + (index % 3) * 0.04) * 100),
          given_name: row.given_name,
          family_name: row.family_name,
          email: row.email,
          phone_e164: row.phone_e164 ?? null,
          company_name: row.company_name ?? null,
          domain: row.domain ?? null,
          master_record_key: members[0],
          member_confidences: {},
        };
      });
      if ((url.searchParams.get("format") ?? "json") === "json") {
        return send(res, 200, { items, entity_type: account ? "account" : "person" });
      }
      res.writeHead(200, { "content-type": "text/csv" });
      return res.end("entity_id,master_key\n");
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/match-scores$/.exec(path)) &&
      req.method === "GET"
    ) {
      const limit = Number(url.searchParams.get("limit") ?? 50);
      const bandLow = url.searchParams.get("band_low");
      const bandHigh = url.searchParams.get("band_high");
      let rows = state.matchScores[match[1]] ?? [];
      if (bandLow !== null) rows = rows.filter((r) => r.match_probability >= Number(bandLow));
      if (bandHigh !== null) rows = rows.filter((r) => r.match_probability < Number(bandHigh));
      return send(res, 200, {
        items: rows.slice(0, limit).map(withConfidence),
        snapshot: 42,
        next_cursor: null,
      });
    }
    // Newest first, a bare array — `read::imports_recent`. The fixtures below
    // are stored in this order (id …0003 before …0002).
    // ── blocking estimate + the config's segment catalog (E6c) ─────────────
    //
    // Field names are `BlockingEstimate`'s, read off the Rust struct: the
    // marginal column is `marginal_pairs`, the running total
    // `cumulative_pairs`. `largest` caps the block list.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/blocking-estimate$/.exec(path)) &&
      req.method === "GET"
    ) {
      // An org with no model has nothing to estimate — a 409 the UI renders as
      // a designed state, not an error.
      if (match[1] === "fresh-dev") {
        return send(res, 409, {
          detail: "no model yet (ER_MODEL_PATH); publish or compile one first",
        });
      }
      const largest = Math.min(50, Number(url.searchParams.get("largest") ?? 5));
      return send(res, 200, {
        total_possible_pairs: 124750,
        candidate_pairs: 1842,
        per_rule: [
          {
            blocking_rule: 'l."email" = r."email"',
            match_key: 0,
            marginal_pairs: 1203,
            cumulative_pairs: 1203,
            has_block_breakdown: true,
          },
          {
            blocking_rule: 'l."phone_e164" = r."phone_e164"',
            match_key: 1,
            marginal_pairs: 512,
            cumulative_pairs: 1715,
            has_block_breakdown: true,
          },
          {
            // A rule that earns almost nothing: the point of the marginal
            // column is that this is visible.
            blocking_rule: "SUBSTRING(l.family_name, 1, 4) = SUBSTRING(r.family_name, 1, 4)",
            match_key: 2,
            marginal_pairs: 127,
            cumulative_pairs: 1842,
            has_block_breakdown: true,
          },
        ].slice(0, 3),
        // `pairs` is C(rows, 2) — what a DEDUPE run scores in the block — not
        // rows*rows. The server used to send the raw product and this mock
        // mirrored it, so both agreed on a number neither should have produced.
        // `largest` is per RULE now, so the slice is applied per match_key.
        largest_blocks: [
          { match_key: 0, key_values: ["", "94103"], rows: 29, pairs: 406 },
          { match_key: 0, key_values: ["smit", "10001"], rows: 14, pairs: 91 },
        ]
          .filter((b) => b.match_key === 0)
          .slice(0, largest),
      });
    }
    // Per-RECORD quality: the distribution, the dimensions, and the worst
    // records. Distinct from `data-quality`, which is per-ATTRIBUTE and feeds
    // the dashboard meter.
    //
    // `fresh-dev` answers `configured: false`, which is the server's own shape
    // for a tenant whose config declares no scoring — and a different fact from
    // "scored, all zero", which a 0 here would read as.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/quality$/.exec(path)) &&
      req.method === "GET"
    ) {
      if (match[1] === "fresh-dev") {
        return send(res, 200, { configured: false, scored: 0 });
      }
      const limit = Math.min(100, Number(url.searchParams.get("limit") ?? 20));
      return send(res, 200, {
        configured: true,
        scored: 800,
        mean_score: 78.4,
        min_score: 21.0,
        max_score: 99.5,
        buckets: { below_50: 46, between_50_80: 322, at_least_80: 432 },
        dimensions: { completeness: 82.1, validity: 74.6, freshness: 78.9 },
        worst: [
          {
            record_key: "crm:C019",
            score: 21.0,
            completeness: 18.0,
            validity: 25.0,
            freshness: 20.0,
          },
          {
            record_key: "billing:B204",
            score: 28.5,
            completeness: 30.0,
            validity: 22.0,
            freshness: 33.5,
          },
        ].slice(0, limit),
      });
    }
    // The profile: column shapes, deterministic findings, and what each column
    // would cost as a blocking key.
    //
    // Every field below is one `read::profile` actually sends, and the column
    // objects carry exactly the 26 the statement projects — NOT the full entity
    // row, which also has id/profile_run_id/created_at/updated_at that the read
    // does not select. Getting that wrong is the whole bug class this mock has
    // caused seven times: a shape the frontend believes in and the server never
    // sends.
    //
    // One thing this mock CANNOT represent: the five value-bearing fields are
    // gated by ROLE upstream, and the mock sees an API key rather than a role.
    // So it serves the steward view, with values present — and a Playwright
    // assertion that a viewer sees them redacted would be a false green against
    // this file. The redaction is covered where it can be covered honestly: a
    // component test that passes the nulled shape directly
    // (`tests/component/profile-redaction.test.tsx`).
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/profile$/.exec(path)) &&
      req.method === "GET"
    ) {
      const subject = url.searchParams.get("subject") ?? "standardized";
      const tier = Number(url.searchParams.get("tier") ?? 1);
      // A corpus nobody has profiled. Not a 404 and not an error — the dataset
      // exists and the question is fair, so the answer is "not yet" and the UI
      // renders the run affordance.
      if (match[1] === "fresh-dev") {
        return send(res, 200, { profiled: false, subject, tier });
      }
      return send(res, 200, {
        profiled: true,
        profile_run_id: "pr_01JMOCK0000000000000000001",
        subject,
        source_system: url.searchParams.get("source") ?? "",
        tier,
        data_snapshot: 42,
        corpus_digest: "sha256:9f1c2d",
        row_count: 800,
        column_count: 3,
        ingest_batch_id: null,
        config_hash: "cfg_7a21",
        model_version: null,
        sampled: false,
        sample_proportion: null,
        sample_seed: null,
        duration_ms: 1840,
        captured_at: "2026-11-02T18:04:11",
        columns: [
          {
            column_name: "email",
            row_count: 800,
            total_row_count: 800,
            non_null_count: 736,
            blank_count: 12,
            distinct_approx: 721,
            distinct_exact: 724,
            distinct_normalized: 719,
            len_min: 9,
            len_max: 34,
            len_avg: 18.7,
            len_p50: 18,
            len_p95: 28,
            lex_min: "aaron@example.com",
            lex_max: "zoe@example.net",
            num_min: null,
            num_max: null,
            num_avg: null,
            num_std: null,
            cast_bigint: 0,
            cast_double: 0,
            cast_date: 0,
            cast_timestamp: 0,
            cast_boolean: 0,
            entropy_bits: 9.4,
            top_values: [
              { value: "sam@example.com", count: 6, share: 0.0082, rank: 1 },
              { value: "test@test.com", count: 4, share: 0.0054, rank: 2 },
            ],
          },
          {
            // A column whose top value dominates: the P003 shape, and the one
            // that destroys a blocking key.
            column_name: "postcode",
            row_count: 800,
            total_row_count: 800,
            non_null_count: 800,
            blank_count: 0,
            distinct_approx: 96,
            distinct_exact: 97,
            distinct_normalized: 97,
            len_min: 5,
            len_max: 5,
            len_avg: 5,
            len_p50: 5,
            len_p95: 5,
            lex_min: "01002",
            lex_max: "99501",
            num_min: 1002,
            num_max: 99501,
            num_avg: 48213.5,
            num_std: 28104.2,
            cast_bigint: 800,
            cast_double: 800,
            cast_date: 0,
            cast_timestamp: 0,
            cast_boolean: 0,
            entropy_bits: 4.1,
            top_values: [{ value: "94103", count: 248, share: 0.31, rank: 1 }],
          },
          {
            // Almost entirely empty. The cheapest blocking key on this corpus
            // and the worst one, which is why the table shows both numbers.
            column_name: "middle_name",
            row_count: 800,
            total_row_count: 800,
            non_null_count: 24,
            blank_count: 3,
            distinct_approx: 21,
            distinct_exact: 21,
            distinct_normalized: 20,
            len_min: 3,
            len_max: 9,
            len_avg: 5.1,
            len_p50: 5,
            len_p95: 8,
            lex_min: "Ann",
            lex_max: "Wilhelm",
            num_min: null,
            num_max: null,
            num_avg: null,
            num_std: null,
            cast_bigint: 0,
            cast_double: 0,
            cast_date: 0,
            cast_timestamp: 0,
            cast_boolean: 0,
            entropy_bits: 4.3,
            top_values: [{ value: "Ann", count: 3, share: 0.125, rank: 1 }],
          },
        ],
        findings: [
          {
            code: "P002",
            severity: "warning",
            column_name: "middle_name",
            message:
              "`middle_name` is 97% empty, so a blocking rule keyed on it would discard 99.9% of pairs before scoring",
            detail: { null_rate: 0.97, pair_loss_from_nulls: 0.999 },
          },
          {
            code: "P003",
            severity: "warning",
            column_name: "postcode",
            message:
              "`postcode` has one value covering 31% of rows (248 of 800), which alone would produce 30,628 comparisons",
            detail: { mode_share: 0.31, mode_count: 248 },
          },
          {
            code: "P004",
            severity: "error",
            column_name: "email",
            message:
              "`email` contains 4 placeholder values (test@test.com), which match each other",
            detail: { sentinel_count: 4 },
          },
          {
            code: "P010",
            severity: "info",
            column_name: "email",
            message:
              "`email` is the most selective usable blocking key: 1,203 pairs, 99.0% of comparisons eliminated, 8% of pairs unreachable to NULLs",
            detail: { key: ["email"], expected_pairs: 1203 },
          },
        ],
        // Empty at tier 1: that tier measures no keys, and an empty array is
        // what "measured nothing" looks like rather than an absent field.
        candidate_keys:
          tier >= 2
            ? [
                {
                  key_columns: ["email"],
                  row_count: 800,
                  covered_rows: 736,
                  distinct_values: 724,
                  expected_pairs: 1203,
                  largest_block_pairs: 15,
                  largest_block_rows: 6,
                  entropy_bits: 9.4,
                  pair_loss_from_nulls: 0.153,
                },
                {
                  key_columns: ["postcode"],
                  row_count: 800,
                  covered_rows: 800,
                  distinct_values: 97,
                  expected_pairs: 34210,
                  largest_block_pairs: 30628,
                  largest_block_rows: 248,
                  entropy_bits: 4.1,
                  pair_loss_from_nulls: 0,
                },
              ]
            : [],
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/profile$/.exec(path)) &&
      req.method === "POST"
    ) {
      // 202 and a job id: the work has not happened yet, and the caller follows
      // it through the jobs read like every other queued kind.
      return send(res, 202, { job_id: "job_01JMOCKPROFILE000000000001" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/segments$/.exec(path)) &&
      req.method === "GET"
    ) {
      // The published config's `segments:` block — name plus predicate, so an
      // operator can see what a slice covers. NOT the campaigns saved-segment
      // store, which lives in the erweb database.
      return send(res, 200, {
        segments: [
          { name: "west", predicate: "addr_region in ('CA','OR','WA')" },
          { name: "recent", predicate: "updated_at > '2026-01-01'" },
        ],
      });
    }

    // ── model registry ──────────────────────────────────────────────────────
    //
    // `active` is a LIST, one entry per name, ordered by name — mirroring
    // `models_index`. It was a single row until activation became unique per
    // (org, name), at which point `find(state == "active")` named an arbitrary
    // ensemble member.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/models$/.exec(path)) &&
      req.method === "GET"
    ) {
      const rows = state.models[match[1]] ?? [];
      const active = rows
        .filter((m) => m.state === "active")
        .sort((a, b) => (a.name > b.name ? 1 : -1))
        .map((m) => ({ name: m.name, version: m.version, model_hash: m.model_hash }));
      return send(res, 200, { items: rows, active });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/models\/compile$/.exec(path)) &&
      req.method === "POST"
    ) {
      const rows = (state.models[match[1]] ??= []);
      const version =
        Math.max(0, ...rows.filter((m) => m.name === "default").map((m) => m.version)) + 1;
      const minted = {
        id: `01jmmodel0000000000000${String(version).padStart(4, "0")}`,
        name: "default",
        version,
        entity_type: "person",
        model_hash: "cc33dd44ee55ff6677889900aabbccddeeff001122334455667788990011aabb",
        model_version_label: `v${String(version).padStart(4, "0")}`,
        // The real server stamps a compiled model with er-compile's current
        // COMPARATOR_ALGORITHM_VERSION.
        comparator_algorithm_version: 1,
        tf_snapshot_id: null,
        state: "draft",
        provenance: { origin: "compiled" },
        created_by: "user:admin@acme.dev",
        activated_at: null,
        created_at: "2026-09-26T12:00:00Z",
      };
      rows.push(minted);
      // `ModelCompiled`: the registry row plus the compiler's notes, which say
      // what it decided (#1354). The row itself, kept for GET, has none.
      return send(res, 201, { ...minted, notes: [] });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/models\/versions$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      const rows = (state.models[match[1]] ??= []);
      const name = body.name ?? "default";
      const version = Math.max(0, ...rows.filter((m) => m.name === name).map((m) => m.version)) + 1;
      const minted = {
        id: `01jmmodel0000000000000${String(rows.length + 90).padStart(4, "0")}`,
        name,
        version,
        entity_type: "person",
        model_hash: "dd44ee55ff6677889900aabbccddeeff001122334455667788990011aabbccdd",
        model_version_label: body.model_version_label,
        // The real server derives this from the uploaded document; a document
        // with no stamp predates versioning, and those all read as 1.
        comparator_algorithm_version: 1,
        tf_snapshot_id: body.tf_snapshot_id ?? null,
        // A draft: authoring a model must not re-cluster a tenant's corpus.
        state: "draft",
        provenance: { origin: "uploaded", by: "admin@acme.dev" },
        created_by: "user:admin@acme.dev",
        activated_at: null,
        created_at: "2026-09-26T12:30:00Z",
      };
      rows.push(minted);
      return send(res, 201, minted);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/models\/([^/]+)\/versions\/(\d+)$/.exec(
        path,
      )) &&
      req.method === "GET"
    ) {
      const row = (state.models[match[1]] ?? []).find(
        (m) => m.name === match[2] && m.version === Number(match[3]),
      );
      if (!row) return send(res, 404, { detail: "not found" });
      return send(res, 200, {
        ...row,
        model_json: "{}",
        // The derived weights view: field names are `model_weights`'s, not the
        // page's wishes — the weight is `log2_bayes_factor`.
        weights: {
          link_type: "dedupe_only",
          probability_two_random_records_match: 0.0001851008630274792,
          blocking_rules: [],
          comparisons: [
            {
              output_column_name: "email",
              comparison_description: "CustomComparison",
              levels: [
                {
                  label: "email is NULL",
                  sql_condition: '"email_l" IS NULL OR "email_r" IS NULL',
                  is_null_level: true,
                  m_probability: null,
                  u_probability: null,
                  log2_bayes_factor: null,
                  tf_adjustment_column: null,
                },
                {
                  label: "Exact match on email",
                  sql_condition: '"email_l" = "email_r"',
                  is_null_level: false,
                  m_probability: 0.7770572781827891,
                  u_probability: 0.00011916543339900672,
                  log2_bayes_factor: 12.670309,
                  tf_adjustment_column: "email",
                },
              ],
            },
          ],
        },
      });
    }
    if (
      (match =
        /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/models\/([^/]+)\/versions\/(\d+)\/evaluation$/.exec(
          path,
        )) &&
      req.method === "GET"
    ) {
      const row = (state.models[match[1]] ?? []).find(
        (m) => m.name === match[2] && m.version === Number(match[3]),
      );
      if (!row) return send(res, 404, { detail: "not found" });
      // Shaped from the server's own arithmetic rather than invented: 6 of 7
      // predicted merges agreed, 2 true matches fell below the threshold. Every
      // ratio below is what confusion_metrics computes from those counts, so a
      // panel that renders these numbers renders real ones.
      const threshold = Number(new URL(req.url, "http://x").searchParams.get("threshold") ?? 0.95);
      const metrics = (tp, fp, fn, tn) => {
        const ratio = (n, d) => (d === 0 ? null : n / d);
        const precision = ratio(tp, tp + fp);
        const recall = ratio(tp, tp + fn);
        const f1 =
          precision !== null && recall !== null && precision + recall > 0
            ? (2 * precision * recall) / (precision + recall)
            : null;
        return {
          tp,
          fp,
          fn,
          tn,
          precision,
          recall,
          f1,
          accuracy: ratio(tp + tn, tp + fp + fn + tn),
        };
      };
      return send(res, 200, {
        name: match[2],
        version: Number(match[3]),
        state: row.state,
        model_version_label: row.model_version_label,
        threshold,
        counts: { labels_for_version: 14, evaluable: 12, no_score: 2, not_a_verdict: 0 },
        overall: metrics(6, 1, 2, 3),
        by_origin: { human: metrics(5, 0, 1, 2), llm: metrics(1, 1, 1, 1) },
        curve: Array.from({ length: 21 }, (_, i) => {
          const t = i / 20;
          // Recall is non-increasing in the threshold; precision rises. Shaped
          // so the panel's curve has the crossing a reader looks for.
          const tp = Math.max(0, 8 - Math.round(i * 0.4));
          const fp = Math.max(0, 7 - Math.round(i * 0.35));
          return { ...metrics(tp, fp, 8 - tp, 4 - Math.min(4, fp)), threshold: t };
        }),
      });
    }
    if (
      (match =
        /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/models\/([^/]+)\/versions\/(\d+)\/activate$/.exec(
          path,
        )) &&
      req.method === "POST"
    ) {
      const rows = state.models[match[1]] ?? [];
      const target = rows.find((m) => m.name === match[2] && m.version === Number(match[3]));
      if (!target) return send(res, 404, { detail: "not found" });
      // Archive only the SAME NAME's active version: other names stay active,
      // which is what makes an ensemble possible.
      for (const m of rows) {
        if (m.name === target.name && m.state === "active") m.state = "archived";
      }
      target.state = "active";
      target.activated_at = "2026-09-26T13:00:00Z";
      // The server answers the activated version's name, version, state and
      // hash, not the registry row (#1354).
      return send(res, 200, {
        name: target.name,
        version: target.version,
        state: target.state,
        model_hash: target.model_hash,
      });
    }

    // ── entity links (E11b) ────────────────────────────────────────────────
    //
    // Mutable per org, because the spec creates and removes links. Keyed by
    // org so the three device projects' orgs cannot race each other, the same
    // reason tags and webhooks got one org per project.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/entities\/([^/]+)\/links$/.exec(path)) &&
      req.method === "GET"
    ) {
      const org = match[1];
      const entityId = decodeURIComponent(match[2]);
      const all = state.entityLinks[org] ?? [];
      // BOTH sides, as `for_entity.sql` does: the entity view asks "what is
      // this related to" and does not know which end it is on.
      return send(res, 200, {
        items: all.filter((l) => l.parent_entity_id === entityId || l.child_entity_id === entityId),
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/entity-links$/.exec(path)) &&
      req.method === "POST"
    ) {
      const org = match[1];
      const body = await readBody(req);
      if (!["household", "company", "related"].includes(body.kind)) {
        return send(res, 422, { detail: "kind must be one of [household, company, related]" });
      }
      if (body.parent_entity_id === body.child_entity_id) {
        return send(res, 422, { detail: "an entity cannot be linked to itself" });
      }
      state.entityLinks[org] ??= [];
      const existing = state.entityLinks[org].find(
        (l) =>
          l.parent_entity_id === body.parent_entity_id &&
          l.child_entity_id === body.child_entity_id &&
          l.kind === body.kind,
      );
      if (existing) {
        // The upsert corrects rather than stacking, as the natural key does.
        existing.note = body.note ?? null;
        existing.updated_at = "2026-10-27T12:00:00.000000Z";
        return send(res, 201, existing);
      }
      const link = {
        id: `01jmlink${String(state.entityLinks[org].length + 1).padStart(4, "0")}`,
        org_id: `uuid-${org}`,
        dataset_id: `uuid-${org}-default`,
        parent_entity_id: body.parent_entity_id,
        child_entity_id: body.child_entity_id,
        kind: body.kind,
        // `manual` is minted by the server, never taken from the body.
        origin: "manual",
        note: body.note ?? null,
        created_by: "steward@acme.dev",
        created_at: "2026-10-27T12:00:00.000000Z",
        updated_at: "2026-10-27T12:00:00.000000Z",
      };
      state.entityLinks[org].push(link);
      return send(res, 201, link);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/entity-links\/([^/]+)$/.exec(path)) &&
      req.method === "DELETE"
    ) {
      const org = match[1];
      const id = decodeURIComponent(match[2]);
      const all = state.entityLinks[org] ?? [];
      const index = all.findIndex((l) => l.id === id);
      if (index < 0) return send(res, 404, { detail: "no such link" });
      all.splice(index, 1);
      return send(res, 200, { deleted: id });
    }

    // ── auto-ingest state (E9c) ────────────────────────────────────────────
    //
    // Two tenants, two designed states. `acme-dev` has a prefix configured and
    // one source that has landed; `fresh-dev` has no bucket at all, which is
    // every tenant until an operator points the poller at one — the panel must
    // read as "not configured", not as "configured and broken".
    //
    // Field names are the entity's. The handler projects a subset of the
    // cursor row — no `id`, no `org_id` — but renames nothing, so this fixture
    // and the generated `S3IngestCursor` binding cannot drift apart.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/s3-ingest$/.exec(path)) &&
      req.method === "GET"
    ) {
      if (match[1] === "fresh-dev") {
        return send(res, 200, { bucket: null, prefix: null, sources: [] });
      }
      return send(res, 200, {
        bucket: "acme-tenant-drops",
        prefix: "tenants/acme",
        sources: [
          {
            source: "crm",
            object_key: "tenants/acme/crm/2026-10-26.csv",
            size_bytes: 20480,
            delivery_id: "01jm0000000000000000000091",
            created_at: "2026-10-01T02:00:00.000000Z",
            updated_at: "2026-10-26T02:00:00.000000Z",
          },
        ],
      });
    }

    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/imports\/recent$/.exec(path)) &&
      req.method === "GET"
    ) {
      const source = url.searchParams.get("source");
      const limit = Number(url.searchParams.get("limit") ?? 20);
      let rows = [...(state.receipts[match[1]] ?? [])].sort((a, b) => (a.id < b.id ? 1 : -1));
      if (source) rows = rows.filter((r) => r.source_system === source);
      return send(res, 200, rows.slice(0, limit));
    }
    // The keyset page: ASCENDING, because `ingest_batch/read/page.sql` is
    // `ORDER BY id` with `id > $after`. This mock used to serve the fixtures in
    // their stored (descending) order, which is how the receipts panel looked
    // correct in every tier while the real endpoint handed it the oldest page.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/imports$/.exec(path)) &&
      req.method === "GET"
    ) {
      const source = url.searchParams.get("source");
      const limit = Number(url.searchParams.get("limit") ?? 50);
      let rows = [...(state.receipts[match[1]] ?? [])].sort((a, b) => (a.id > b.id ? 1 : -1));
      if (source) rows = rows.filter((r) => r.source_system === source);
      return send(res, 200, { items: rows.slice(0, limit), next_cursor: null });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/imports$/.exec(path)) &&
      req.method === "POST"
    ) {
      const org = match[1];
      const source = url.searchParams.get("source") ?? "unknown";
      req.resume(); // drain the multipart body; the mock never parses it
      await new Promise((resolve) => req.on("end", resolve));
      // Mirror erserver: the source must be in the ACTIVE config, drafts don't count.
      const known = sourceNames(state.configs[org]?.yaml);
      if (!known.includes(source)) {
        return send(res, 422, {
          detail:
            `source '${source}' is not in the active config (known: ${known.join(", ")}); ` +
            `publish a config version containing sources.${source} first`,
        });
      }
      const job = sampleJob(state, org, source);
      return send(res, 202, { delivery_id: `mockdelivery-${source}`, job });
    }
    // ---- connections (#1604) and dataset bindings (#1605) --------------
    //
    // Each refusal is er-server's, in its words: the specs assert the reason
    // reaches the screen, so a mock that refused differently would test a
    // screen the real server never produces.
    //
    // A bare array, like `/webhooks` (`envelopes.json`: `bare`).
    if ((match = /^\/v1\/orgs\/([^/]+)\/connections$/.exec(path)) && req.method === "GET") {
      return send(
        res,
        200,
        (state.connections[match[1]] ?? []).filter((c) => c.active),
      );
    }
    // Who an S3 connection's role trusts (#1848): the deployment's one
    // connector role. Before the `{connection_id}` route below, which
    // would otherwise read `aws-principal` as an id — er-server's router
    // prefers the static segment the same way.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/connections\/aws-principal$/.exec(path)) &&
      req.method === "GET"
    ) {
      return send(res, 200, {
        principal: "arn:aws:iam::123456789012:role/er-dev-connector-pod",
        principal_arn_like: "arn:aws:iam::123456789012:role/er-dev-connector-pod",
      });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/connections$/.exec(path)) && req.method === "POST") {
      const org = match[1];
      const body = await readBody(req);
      const refuse = (status, detail) => send(res, status, { detail });
      const name = String(body.name ?? "").trim();
      if (!name) return refuse(422, "name is required");
      if (body.provider !== "s3" && body.provider !== "salesforce") {
        return refuse(
          422,
          `provider ${JSON.stringify(body.provider)} is not supported; this system connects to s3 and salesforce`,
        );
      }
      const directions = body.directions ?? ["ingress", "egress"];
      if (!Array.isArray(directions) || directions.length === 0) {
        return refuse(422, "directions, when given, names at least one of ingress, egress");
      }
      const rows = (state.connections[org] ??= []);
      if (rows.some((c) => c.active && c.name === name)) {
        return refuse(409, `a connection named ${JSON.stringify(name)} already exists`);
      }
      connectionSeq += 1;
      const id = `01jmconnnew${String(connectionSeq).padStart(15, "0")}`;
      const display_name = String(body.display_name ?? "").trim() || null;
      const ordered = ["ingress", "egress"].filter((d) => directions.includes(d));
      let row;
      if (body.provider === "s3") {
        const settings = body.settings ?? {};
        for (const key of ["bucket", "region", "role_arn"]) {
          if (!String(settings[key] ?? "").trim()) {
            return refuse(422, `settings.${key} is required for an s3 connection`);
          }
        }
        if (!/^arn:aws:iam::\d{12}:role\/[\w+=,.@\/-]+$/.test(settings.role_arn)) {
          return refuse(
            422,
            `settings.role_arn ${JSON.stringify(settings.role_arn)} is not an IAM role ARN like arn:aws:iam::123456789012:role/er-ingest`,
          );
        }
        row = s3Connection(id, name, {
          display_name,
          directions: ordered,
          created_at: new Date().toISOString(),
          settings: {
            bucket: settings.bucket.trim(),
            prefix: String(settings.prefix ?? "").trim(),
            region: settings.region.trim(),
            role_arn: settings.role_arn.trim(),
            external_id: `er-${id.slice(-24)}`,
          },
        });
      } else {
        for (const key of ["instance_url", "client_id", "client_secret"]) {
          if (!String(body[key] ?? "").trim()) return refuse(422, `${key} is required`);
        }
        let host;
        try {
          host = new URL(body.instance_url).host;
        } catch {
          return refuse(422, `${body.instance_url} is not a URL`);
        }
        // The client id and secret are accepted and dropped: no endpoint ever
        // returns them, so the mock has nowhere it would need them.
        row = sfConnection(id, name, host, {
          display_name,
          directions: ordered,
          created_at: new Date().toISOString(),
        });
      }
      rows.push(row);
      return send(res, 201, row);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/connections\/([^/]+)\/test$/.exec(path)) &&
      req.method === "POST"
    ) {
      const row = (state.connections[match[1]] ?? []).find((c) => c.id === match[2] && c.active);
      if (!row) return send(res, 404, { detail: "connection not found" });
      // The S3 test assumes the customer's role, which this mock can never
      // do: it fails the way the real one does before the trust policy names
      // this system. The Salesforce test passes.
      const ok = row.provider === "salesforce";
      const detail = ok
        ? `obtained a client-credentials token from ${row.instance_url}`
        : `could not list s3://${row.settings.bucket}/${row.settings.prefix} as ${row.settings.role_arn}: AccessDenied`;
      row.last_checked_at = new Date().toISOString();
      row.last_check_ok = ok;
      row.last_check_detail = detail;
      return send(res, 200, { id: row.id, ok, detail });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/connections\/([^/]+)$/.exec(path))) {
      const [, org, id] = match;
      const row = (state.connections[org] ?? []).find((c) => c.id === id && c.active);
      if (req.method === "GET") {
        return row ? send(res, 200, row) : send(res, 404, { detail: "connection not found" });
      }
      if (req.method === "PATCH") {
        if (!row) return send(res, 404, { detail: "connection not found" });
        const body = await readBody(req);
        if (typeof body.display_name === "string") {
          row.display_name = body.display_name.trim() || null;
        }
        if (Array.isArray(body.directions)) row.directions = body.directions;
        return send(res, 200, row);
      }
      if (req.method === "DELETE") {
        if (!row) return send(res, 200, { deleted: false });
        const uses = (state.bindings[org] ?? [])
          .filter((b) => b.connection_id === id)
          .map(
            (b) =>
              `${b.direction === "ingress" ? "source" : "destination"} binding ${b.id} on dataset '${b.dataset}'`,
          );
        if (uses.length > 0) {
          return send(res, 409, {
            detail: `connection ${id} is in use by ${uses.join("; ")}; remove those first`,
          });
        }
        row.active = false;
        return send(res, 200, { deleted: true });
      }
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/bindings$/.exec(path)) &&
      req.method === "GET"
    ) {
      return send(
        res,
        200,
        (state.bindings[match[1]] ?? [])
          .filter((b) => b.dataset === match[2])
          .map((b) => bindingView(match[1], b)),
      );
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/bindings$/.exec(path)) &&
      req.method === "POST"
    ) {
      const [, org, ds] = match;
      const body = await readBody(req);
      const refuse = (status, detail) => send(res, status, { detail });
      const connection = (state.connections[org] ?? []).find(
        (c) => c.id === body.connection_id && c.active,
      );
      if (!connection) {
        return refuse(404, `no connection '${String(body.connection_id)}' in org '${org}'`);
      }
      if (!connection.directions.includes(body.direction)) {
        return refuse(
          422,
          `connection '${connection.name}' does not carry ${String(body.direction)}; its directions are ${JSON.stringify(connection.directions)}`,
        );
      }
      bindingSeq += 1;
      const base = {
        id: `01jmbindnew${String(bindingSeq).padStart(15, "0")}`,
        dataset: ds,
        connection_id: connection.id,
        provider: connection.provider,
        direction: body.direction,
        source: null,
        read: null,
        cadence: null,
        schedule_id: null,
        result_kinds: null,
        format: null,
        trigger: null,
        path_template: null,
        created_at: new Date().toISOString(),
      };
      const rows = (state.bindings[org] ??= []);
      let row;
      if (body.direction === "ingress") {
        const source = String(body.source ?? "").trim();
        const known = sourceNames(state.configs[org]?.yaml);
        if (!known.includes(source)) {
          return refuse(
            422,
            `source '${source}' is not in the dataset's published config (it declares ${known.join(", ") || "no sources"})`,
          );
        }
        if (connection.provider === "salesforce" && body.cadence === "continuous") {
          return refuse(
            422,
            "a salesforce source needs a cron cadence (each pull is an extract job); `continuous` polling is for object storage",
          );
        }
        if (connection.provider === "salesforce" && !String(body.read?.object ?? "").trim()) {
          return refuse(422, 'read is required for a salesforce source: {"object": "Contact"}');
        }
        if (
          rows.some((b) => b.dataset === ds && b.direction === "ingress" && b.source === source)
        ) {
          return refuse(
            409,
            `source '${source}' already has a binding; one binding feeds a source`,
          );
        }
        const pattern = body.read?.key_pattern ?? "{source}/*.csv";
        if (connection.provider === "s3" && !/^([^{}*]+\/)?\{source\}\/\*\.csv$/.test(pattern)) {
          return refuse(
            422,
            `read.key_pattern ${JSON.stringify(pattern)} must have the shape [<dir>/]{source}/*.csv`,
          );
        }
        row = {
          ...base,
          source,
          read: connection.provider === "salesforce" ? body.read : { key_pattern: pattern },
          cadence: body.cadence,
          schedule_id:
            body.cadence === "continuous"
              ? null
              : `01jmschedbind${String(bindingSeq).padStart(13, "0")}`,
        };
        // A source on a cron owns one `extract` schedule, written with it —
        // the cadence rides on the scheduler, never a second one.
        if (row.schedule_id && connection.provider === "salesforce") {
          (state.schedules[org] ??= []).push({
            id: row.schedule_id,
            kind: "extract",
            cron: row.cadence,
            enabled: true,
            source: "binding",
            last_enqueued_at: null,
            params: scheduleParamsView("extract", {
              connection_id: connection.id,
              source,
              ...row.read,
            }),
          });
        }
      } else if (body.direction === "egress") {
        if (connection.provider !== "s3") {
          return refuse(
            422,
            "a salesforce connection cannot be a file destination; Salesforce writeback is configured through writeback policies",
          );
        }
        if (body.format === "csv" && (body.result_kinds ?? []).includes("duplicates")) {
          return refuse(
            422,
            "duplicates are delivered as jsonl or parquet: a group's member list does not flatten into CSV; choose another format, or deliver duplicates to their own destination",
          );
        }
        row = {
          ...base,
          result_kinds: body.result_kinds,
          format: body.format,
          trigger: body.trigger,
          path_template: body.path_template ?? "{dataset}/{run_id}/{kind}.{format}",
        };
      } else {
        return refuse(
          422,
          `direction ${JSON.stringify(body.direction)} is neither ingress nor egress`,
        );
      }
      rows.push(row);
      return send(res, 201, bindingView(org, row));
    }
    // A destination's delivery journal and "deliver now / retry" (#1607). The
    // refusals are er-server's, in its words: an absent binding is a 404, a
    // source a 422, no succeeded run a 409, an unknown run a 404.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/bindings\/([^/]+)\/deliveries$/.exec(
        path,
      )) &&
      req.method === "GET"
    ) {
      const [, org, ds, id] = match;
      const binding = (state.bindings[org] ?? []).find((b) => b.id === id && b.dataset === ds);
      if (!binding) return send(res, 404, { detail: `no binding '${id}' on dataset '${ds}'` });
      if (binding.direction !== "egress") {
        return send(res, 422, {
          detail: `binding '${id}' is a source; deliveries go to a destination`,
        });
      }
      const raw = Number.parseInt(url.searchParams.get("limit") ?? "", 10);
      const limit = Math.min(Math.max(Number.isNaN(raw) ? 50 : raw, 1), 200);
      return send(
        res,
        200,
        journalFor(org, id)
          .slice(0, limit)
          .map((row) => deliveryItem(org, row)),
      );
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/bindings\/([^/]+)\/deliveries$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      const [, org, ds, id] = match;
      const body = await readBody(req);
      if (Object.keys(body).some((key) => key !== "run_id")) {
        return send(res, 422, { detail: "unknown field in the delivery request" });
      }
      const binding = (state.bindings[org] ?? []).find((b) => b.id === id && b.dataset === ds);
      if (!binding) return send(res, 404, { detail: `no binding '${id}' on dataset '${ds}'` });
      if (binding.direction !== "egress") {
        return send(res, 422, {
          detail: `binding '${id}' is a source; deliveries go to a destination`,
        });
      }
      // The run is pinned now: the latest succeeded as of this request.
      const runId = typeof body.run_id === "string" ? body.run_id : null;
      const run = (state.jobs[org] ?? []).find(
        (job) =>
          job.state === "succeeded" &&
          DELIVERABLE_RUNS.includes(job.kind) &&
          (runId === null || job.id === runId),
      );
      if (!run) {
        return runId === null
          ? send(res, 409, {
              detail: `no run has succeeded on dataset '${ds}' yet; there is nothing to deliver`,
            })
          : send(res, 404, { detail: `no succeeded run '${runId}' on dataset '${ds}'` });
      }
      deliverSeq += 1;
      // Queued, and nothing journaled yet: the job writes its rows when it
      // runs, which `/__deliver` plays.
      const job = {
        id: `01jmdeliver${String(deliverSeq).padStart(15, "0")}`,
        org_id: org,
        kind: "deliver",
        params: { binding_id: binding.id, run_id: run.id, trigger: "manual" },
        state: "queued",
        priority: 0,
        idempotency_key: null,
        run_id: null,
        attempt: 0,
        max_attempts: 3,
        error_class: null,
        error_detail: null,
        ...jobTimestamps(),
      };
      (state.jobs[org] ??= []).unshift(job);
      return send(res, 202, { job_id: job.id, run_id: run.id, state: job.state });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/bindings\/([^/]+)$/.exec(path))) {
      const [, org, ds, id] = match;
      const rows = state.bindings[org] ?? [];
      const row = rows.find((b) => b.id === id && b.dataset === ds);
      if (req.method === "GET") {
        return row
          ? send(res, 200, bindingView(org, row))
          : send(res, 404, { detail: "binding not found" });
      }
      if (req.method === "PATCH") {
        if (!row) return send(res, 404, { detail: "binding not found" });
        const body = await readBody(req);
        for (const key of [
          "read",
          "cadence",
          "result_kinds",
          "format",
          "trigger",
          "path_template",
        ]) {
          if (body[key] !== undefined) row[key] = body[key];
        }
        // A cadence change retargets the same schedule.
        const owned = (state.schedules[org] ?? []).find((sc) => sc.id === row.schedule_id);
        if (owned && typeof body.cadence === "string") owned.cron = body.cadence;
        return send(res, 200, bindingView(org, row));
      }
      if (req.method === "DELETE") {
        const index = rows.findIndex((b) => b.id === id && b.dataset === ds);
        if (index >= 0) {
          const [gone] = rows.splice(index, 1);
          // The schedule goes with the binding that owns it.
          state.schedules[org] = (state.schedules[org] ?? []).filter(
            (sc) => sc.id !== gone.schedule_id,
          );
        }
        return send(res, 200, { deleted: index >= 0 });
      }
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/schedules$/.exec(path)) &&
      req.method === "GET"
    ) {
      return send(res, 200, state.schedules[match[1]] ?? []);
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/schedules$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      // The server's two refusals, in its words: a kind it will not schedule,
      // and a pull whose params the extract parser rejects (a bare `{}` would
      // enqueue a job that fails at planning on every tick).
      if (!SCHEDULABLE_KINDS.includes(body.kind)) {
        return send(res, 422, { detail: `kind '${String(body.kind)}' is not schedulable` });
      }
      if (body.kind === "extract") {
        for (const key of ["connection_id", "object", "source"]) {
          const value = body.params?.[key];
          if (typeof value !== "string" || value.trim() === "") {
            return send(res, 422, {
              detail: `param: ${key} is required and must be a non-empty string`,
            });
          }
        }
      }
      // A counter, not the list length: two specs creating and deleting in
      // one org would otherwise mint the same id twice and delete each
      // other's rows.
      scheduleSeq += 1;
      const schedule = {
        id: `01jmschednew${String(scheduleSeq).padStart(14, "0")}`,
        kind: String(body.kind ?? ""),
        cron: String(body.cron ?? ""),
        enabled: true,
        source: "api",
        last_enqueued_at: null,
        // The list serves the params through the kind's allowlist, as
        // er-server's `schedule_params_view` does (#1648): only the keys the
        // kind's job reads, so a stray key is never echoed back.
        params: scheduleParamsView(String(body.kind ?? ""), body.params),
      };
      (state.schedules[match[1]] ??= []).push(schedule);
      // `ScheduleCreated` is the id, the kind and the cron, not the row (#1354).
      return send(res, 201, { id: schedule.id, kind: schedule.kind, cron: schedule.cron });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/schedules\/([^/]+)$/.exec(path)) &&
      req.method === "PATCH"
    ) {
      const row = (state.schedules[match[1]] ?? []).find((r) => r.id === match[2]);
      if (!row || row.source !== "api") {
        return send(res, 409, { detail: "unknown or config-owned schedule" });
      }
      const body = await readBody(req);
      row.enabled = Boolean(body.enabled);
      return send(res, 200, { id: row.id, enabled: row.enabled });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/schedules\/([^/]+)$/.exec(path)) &&
      req.method === "DELETE"
    ) {
      const rows = state.schedules[match[1]] ?? [];
      const index = rows.findIndex((r) => r.id === match[2]);
      if (index >= 0) rows.splice(index, 1);
      return send(res, 200, { deleted: index >= 0 });
    }
    // ---- webhooks -------------------------------------------------------
    //
    // Three different envelopes, which is the whole reason this block spells
    // each one out: `/webhooks` is a BARE array, `/webhooks/events` wraps in
    // `{events}`, `/webhooks/deliveries` wraps in `{deliveries}`. Those are the
    // real handlers' shapes (`webhooks_index` returns `Json(json!(out))`, the
    // other two `Json(json!({...}))`), and getting one wrong here would make
    // the mock agree with a BFF that is wrong about the real server — the
    // false-green the jobs route already shipped once.
    if ((match = /^\/v1\/orgs\/([^/]+)\/webhooks\/events$/.exec(path)) && req.method === "GET") {
      // A fixture copy of `webhook::EVENT_CATALOG`, which is the authority and
      // is itself gated by `pg_webhook_catalog.rs`. The descriptions are
      // shortened; the NAMES must match, because the subscribe form offers
      // exactly what this returns.
      return send(res, 200, {
        events: [
          {
            event: "job.succeeded",
            description:
              "A queued job finished successfully, once per outcome rather than per attempt.",
          },
          {
            event: "job.failed",
            description: "A job failed terminally. The payload carries its error_class.",
          },
          { event: "job.canceled", description: "An operator canceled the job." },
          {
            event: "config.published",
            description:
              "A config version became active. Carries the change tier and the blocks that moved.",
          },
          { event: "import.received", description: "A delivery landed and its run was queued." },
          {
            event: "review.resolved",
            description: "A steward's resolution was applied to the lake, dismissals included.",
          },
          {
            event: "entity.created",
            description:
              "A run created entities that did not exist before. Aggregated per kind per run.",
          },
          {
            event: "entity.member_added",
            description:
              "Records joined entities that already existed. Aggregated per kind per run.",
          },
          {
            event: "entity.member_removed",
            description: "Records left entities that survived. Aggregated per kind per run.",
          },
          {
            event: "entity.merged",
            description: "Entities were merged into one. Aggregated per kind per run.",
          },
          {
            event: "entity.split",
            description: "An entity separated into several. Aggregated per kind per run.",
          },
          {
            event: "entity.retired",
            description: "Entities stopped existing. Aggregated per kind per run.",
          },
          {
            event: "entity.write_back",
            description:
              "A resolution was applied; carries the resulting master record and its members. Not aggregated — one per affected entity.",
          },
        ],
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/webhooks\/deliveries$/.exec(path)) &&
      req.method === "GET"
    ) {
      const wanted = url.searchParams.get("webhook_id");
      const wantedState = url.searchParams.get("state");
      if (wantedState && !["pending", "delivered", "failed"].includes(wantedState)) {
        return send(res, 422, {
          detail: `unknown state '${wantedState}' (pending, delivered, failed)`,
        });
      }
      let rows = state.deliveries[match[1]] ?? [];
      if (wanted) rows = rows.filter((d) => d.webhook_id === wanted);
      if (wantedState) rows = rows.filter((d) => d.state === wantedState);
      return send(res, 200, { deliveries: rows });
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/webhooks$/.exec(path)) && req.method === "GET") {
      return send(
        res,
        200,
        (state.webhooks[match[1]] ?? []).map((w) => ({
          id: w.id,
          url: w.url,
          events: w.events,
          active: w.active,
          // `WebhookItem.dataset` (#1609): the dataset by name, or null for a
          // subscription that receives every dataset's events.
          dataset: w.dataset ?? null,
        })),
      );
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/webhooks$/.exec(path)) && req.method === "POST") {
      const body = await readBody(req);
      const target = String(body.url ?? "");
      if (target.trim() === "") {
        return send(res, 422, { detail: "url is required" });
      }
      // The real server runs this through the outbound-URL guard. Reproducing
      // the refusal for the obvious private targets keeps the spec able to
      // assert that a tenant admin cannot aim the control plane inward.
      if (/^https?:\/\/(localhost|127\.|10\.|169\.254\.|192\.168\.)/.test(target)) {
        return send(res, 422, { detail: `refusing ${target}: resolves to a private address` });
      }
      const rows = (state.webhooks[match[1]] ??= []);
      const made = {
        id: `01jmwhnew${String(rows.length).padStart(17, "0")}`,
        url: target,
        events: Array.isArray(body.events) ? body.events.map(String) : [],
        active: true,
        dataset: typeof body.dataset === "string" && body.dataset ? body.dataset : null,
      };
      rows.push(made);
      // The signing secret is returned once and never listed again.
      return send(res, 201, { ...made, secret: "a".repeat(48) });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/webhooks\/([^/]+)$/.exec(path)) &&
      req.method === "DELETE"
    ) {
      const rows = state.webhooks[match[1]] ?? [];
      const index = rows.findIndex((r) => r.id === match[2]);
      if (index >= 0) rows.splice(index, 1);
      return send(res, 200, { deleted: index >= 0 });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/insights\/sources$/.exec(path)) &&
      req.method === "GET"
    ) {
      // Per-source attribution for the newest run, worst first. The counts sum
      // to the newest snapshot's corpus-wide figures (13 records, 6 duplicate)
      // because the real server assembles both from ONE group computation — a
      // mock whose totals disagreed would make a broken writer look correct.
      const series = state.insights[match[1]] ?? [];
      const newest = series[0];
      if (!newest) {
        return send(res, 200, { snapshot: 3, run_id: null, sources: [] });
      }
      return send(res, 200, {
        snapshot: 3,
        run_id: newest.run_id,
        sources: [
          {
            run_id: newest.run_id,
            source_system: "webforms",
            captured_at: newest.captured_at,
            records: 4,
            duplicate_records: 3,
            contributed_groups: 2,
            duplicate_rate: 0.75,
          },
          {
            run_id: newest.run_id,
            source_system: "crm",
            captured_at: newest.captured_at,
            records: 5,
            duplicate_records: 2,
            contributed_groups: 2,
            duplicate_rate: 0.4,
          },
          {
            run_id: newest.run_id,
            source_system: "billing",
            captured_at: newest.captured_at,
            records: 4,
            duplicate_records: 1,
            contributed_groups: 1,
            duplicate_rate: 0.25,
          },
        ],
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/insights$/.exec(path)) &&
      req.method === "GET"
    ) {
      // `{snapshot, series}` — the real envelope. The BFF unwraps to the bare
      // array the browser contract uses, and a mock that answered a bare array
      // would make a wrong BFF look right.
      const limit = Number(url.searchParams.get("limit") ?? 50);
      return send(res, 200, {
        snapshot: 3,
        series: (state.insights[match[1]] ?? []).slice(0, limit),
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/config$/.exec(path)) &&
      req.method === "GET"
    ) {
      const config = state.configs[match[1]];
      return config ? send(res, 200, config) : send(res, 404, { detail: "no active config" });
    }
    // The real API stores named word sets and returns canonical rows plus an
    // apply job. Storage is currently org-shared, matching the backend CSV path.
    if ((match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/ignore-words$/.exec(path))) {
      const org = match[1];
      const defaults = [
        "co",
        "company",
        "corp",
        "corporation",
        "gmbh",
        "inc",
        "incorporated",
        "limited",
        "llc",
        "llp",
        "lp",
        "ltd",
        "plc",
      ].map((word) => ({ word, dictionary: "legal_suffixes" }));
      if (req.method === "GET")
        return send(res, 200, { rows: (state.ignoreWords ??= {})[org] ?? defaults });
      if (req.method === "PUT") {
        const body = await readBody(req);
        const input = body.rows ?? [];
        if (
          input.some(
            (row) =>
              !row.word?.trim() ||
              !row.dictionary?.trim() ||
              /[\s,]/.test(row.word.trim()) ||
              row.dictionary.includes(","),
          )
        ) {
          return send(res, 422, { detail: "one word and a dictionary name required" });
        }
        const unique = new Map(
          input.map((row) => {
            const normalized = {
              word: row.word.trim().toLowerCase(),
              dictionary: row.dictionary.trim().toLowerCase(),
            };
            return [JSON.stringify(normalized), normalized];
          }),
        );
        const rows = [...unique.values()].sort(
          (a, b) => a.word.localeCompare(b.word) || a.dictionary.localeCompare(b.dictionary),
        );
        (state.ignoreWords ??= {})[org] = rows;
        return send(res, 200, { rows, apply_job: "job_mockdictionary" });
      }
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/lexicon$/.exec(path)) &&
      req.method === "GET"
    ) {
      const pairs = (state.lexicons ??= {})[match[1]] ?? [
        { variant_a: "bob", variant_b: "robert" },
        { variant_a: "anthony", variant_b: "tony" },
      ];
      return send(res, 200, { pairs });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/lexicon$/.exec(path)) &&
      req.method === "PUT"
    ) {
      const body = await readBody(req);
      const pairs = Array.isArray(body.pairs) ? body.pairs : [];
      (state.lexicons ??= {})[match[1]] = pairs;
      return send(res, 200, { pairs, apply_job: "job_mocklexicon" });
    }
    // #1717: the config studio's assistants, er-server's since the model
    // calls moved there. Shapes are er-server's `ConfigExplainOut` and
    // `ConfigProposalOut`; nothing is stored here, exactly as there.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/config\/explain$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      return send(res, 200, {
        block: String(body.block ?? ""),
        explanation:
          "This rule decides which record pairs are even compared. Removing it would compare every record against every other, which is the cost this block exists to bound.",
        abstention: null,
        model: "claude-opus-5-5",
      });
    }
    // The draft echoes the PUBLISHED config with the review threshold nudged,
    // because er-server refuses an unchanged document as a draft — a mock that
    // returned the input verbatim would exercise only the decline path.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/config\/draft$/.exec(path)) &&
      req.method === "POST"
    ) {
      await readBody(req);
      const current = String(state.configs[match[1]]?.yaml ?? "entity_type: person\nsources: []\n");
      const edited = current.includes("review_low:")
        ? current.replace(/review_low:\s*[0-9.]+/, "review_low: 0.72")
        : `${current.trimEnd()}\nthresholds:\n  review_low: 0.72\n  auto_merge: 0.95\n`;
      return send(res, 200, {
        drafted: true,
        yaml: edited,
        summary: "Raised the review threshold to 0.72.",
        model: "claude-opus-5-5",
      });
    }
    // The starter: the three matching blocks only, on an attribute every
    // fixture config maps.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/config\/starter$/.exec(path)) &&
      req.method === "POST"
    ) {
      return send(res, 200, {
        drafted: true,
        yaml: 'blocking:\n  - { key_type: email_exact, expr: "email" }\ncomparisons:\n  email:\n    levels: [exact]\nthresholds:\n  review_low: 0.62\n  auto_merge: 0.96\n',
        summary: "Blocks on email, scores it exactly, conservative auto-merge at 0.96.",
        model: "claude-opus-5-5",
      });
    }
    // #1718: the profile narrative and enrichment, er-server's since the model
    // calls moved there. The redaction and the allowlist are er-server's now,
    // pinned by its own tests (`profile_narrative`, `er-ai`'s `enrich`), so
    // these answer as er-server does after validation.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/profile\/explain$/.exec(path)) &&
      req.method === "POST"
    ) {
      await readBody(req);
      return send(res, 200, {
        summary:
          "This corpus is 800 rows across three columns and is mostly complete.\n\nTwo things will hurt matching: one postcode value covers 31% of the rows, so blocking on it would put 248 records in a single block, and the email column holds four placeholder values that compare equal to each other.\n\nMap the placeholders to NULL at standardisation, and prefer email over postcode as the blocking key.",
        blocking: ["email", "postcode + family_name"],
        abstention: null,
        model: "claude-opus-5-5",
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/golden-records\/([^/]+)\/enrich$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      return send(res, 200, {
        suggestions: [
          {
            field: "addr_unit",
            value: "Suite 410",
            reason: "Unit is empty but the street address implies a multi-unit building.",
          },
        ],
        refused: false,
        model: "claude-opus-5-5",
      });
    }
    // #1617: the survivorship suggestion, scripted over the draft it is sent:
    // email moves to `recency` and phone to `source_priority` (each unless the
    // draft already says so), and the trust order puts `billing` last. The
    // shape is er-server's `SurvivorshipSuggestOut`; the statistics arrays are
    // left empty, because the screen reads only the rules and the order.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/survivorship\/suggest$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      const yamlText = String(body.yaml ?? state.configs[match[1]]?.yaml ?? "");
      const chainOf = (attribute) => {
        const found = new RegExp(`\\n\\s*${attribute}:\\s*\\[([^\\]]*)\\]`).exec(yamlText);
        return found
          ? found[1]
              .split(",")
              .map((r) => r.trim())
              .filter(Boolean)
          : [];
      };
      const rules = [];
      const suggest = (attribute, suggested, confidence, reason) => {
        const current = chainOf(attribute);
        if (current.join(",") !== suggested.join(",")) {
          rules.push({ attribute, current, suggested, confidence, reason, basis: "profile" });
        }
      };
      suggest(
        "email",
        ["recency", "source_priority"],
        0.85,
        "Where sources disagree on email (20 entities), the most recent record carries the value the other sources agree on 100% of the time.",
      );
      suggest(
        "phone_e164",
        ["source_priority", "recency"],
        0.85,
        "crm's phone_e164 agrees with another source 100% of the time and billing's 0%: trust the source, not the date.",
      );
      const billingLast = /\n {2}billing:[ \t]*\n(?: {4}.*\n)*? {4}priority_rank:[ \t]*3\b/.test(
        yamlText,
      );
      return send(res, 200, {
        snapshot: 42,
        ai_status: "answered",
        ai_detail: null,
        model: "claude-opus-5-5",
        rules,
        trust: billingLast
          ? null
          : {
              order: [
                { source: "crm", rank: 1, current_rank: 1 },
                { source: "webforms", rank: 2, current_rank: 3 },
                { source: "billing", rank: 3, current_rank: 2 },
              ],
              reason:
                "Ordered by how often each source's values agree with another source where source trust decides (phone_e164: crm 100% against billing 0%).",
              basis: "profile",
            },
        contests: [],
        statistics: [],
      });
    }
    // #1616: the survivorship preview. Deterministic over the draft it is
    // sent: it turns the sampled
    // entity's "Bob" into "Robert" once the given-name chain carries `longest`;
    // anything else leaves the sample as it is.
    // The draft is kept so a spec can assert what the studio actually sent.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/survivorship\/preview$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      const yamlText = String(body.yaml ?? "");
      (state.survivorshipPreviews ??= []).push(yamlText);
      const longest = /given_name:\s*\[[^\]]*longest/.test(yamlText);
      const field = (column, current, proposed, source, rule) => ({
        column,
        attribute: column,
        current_value: current,
        proposed_value: proposed,
        current_source: "crm",
        proposed_source: source,
        current_rule: "source_priority",
        proposed_rule: rule,
        changed: current !== proposed,
      });
      const fields = [
        field(
          "given_name",
          "Bob",
          longest ? "Robert" : "Bob",
          longest ? "billing" : "crm",
          longest ? "longest" : "source_priority",
        ),
        field("family_name", "Chen", "Chen", "crm", "source_priority"),
        field("email", "robert.chen@example.com", "robert.chen@example.com", "crm", "validated"),
      ];
      const changed = fields.filter((f) => f.changed).length;
      return send(res, 200, {
        snapshot: 42,
        sampled: 1,
        changed_entities: changed > 0 ? 1 : 0,
        changed_fields: changed,
        entities: [{ entity_id: "ent_mock_chen", members: 3, changed: changed > 0, fields }],
      });
    }
    // #1615: the transform preview. Three delivered values of whatever column
    // the draft maps the attribute from, run through the draft's own rules by
    // a small interpreter of the plain operations — enough for a spec to watch
    // a rule it added change the raw values. The engine's SQL is the authority
    // (er-cli's lake e2e proves the preview equals the stage); this only has to
    // be deterministic.
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/transforms\/preview$/.exec(path)) &&
      req.method === "POST"
    ) {
      const body = await readBody(req);
      let doc = {};
      try {
        doc = parseYaml(String(body.yaml ?? "")) ?? {};
      } catch {
        return send(res, 422, { detail: "config is not valid YAML or does not match S6" });
      }
      const column = doc.sources?.[body.source]?.columns?.[body.attribute];
      if (typeof column !== "string") {
        return send(res, 422, {
          detail: `source "${String(body.source)}" maps no attribute "${String(body.attribute)}"`,
        });
      }
      const rules = Array.isArray(doc.transforms?.[body.attribute])
        ? doc.transforms[body.attribute]
        : [];
      const apply = (value, rule) => {
        if (value === null) return null;
        switch (rule.op) {
          case "trim":
            return value.trim();
          case "lower":
            return value.toLowerCase();
          case "upper":
            return value.toUpperCase();
          case "strip":
            return [...String(rule.chars ?? "")].reduce((v, c) => v.split(c).join(""), value);
          case "replace":
            return value.split(String(rule.from ?? "")).join(String(rule.to ?? ""));
          case "regex_replace":
            return value.replace(
              new RegExp(String(rule.pattern ?? ""), "g"),
              String(rule.replacement ?? ""),
            );
          case "default":
            return value.trim() === "" ? String(rule.value ?? "") : value;
          default:
            return value;
        }
      };
      const raws = [
        ["  Ada@Example.COM ", 12, "C001"],
        ["grace@example.com", 7, "C002"],
        ["N/A", 3, "C003"],
      ];
      const values = raws.slice(0, Number(body.sample ?? 20)).map(([raw, records, id]) => {
        const steps = [];
        let acc = raw;
        for (const rule of rules) {
          acc = apply(acc, rule);
          steps.push(acc);
        }
        const finalValue = rules.length > 0 ? acc : raw;
        const std =
          finalValue === null || finalValue.trim() === "" || finalValue === "N/A"
            ? null
            : finalValue.trim().toLowerCase();
        return {
          raw,
          records,
          example_record_id: id,
          steps,
          final_value: finalValue,
          standardized: [
            { column: body.attribute === "phone" ? "phone_e164" : body.attribute, value: std },
          ],
        };
      });
      return send(res, 200, {
        snapshot: 42,
        source: body.source,
        attribute: body.attribute,
        column,
        rules,
        records: 22,
        distinct_values: 3,
        values,
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/config\/versions$/.exec(path)) &&
      req.method === "GET"
    ) {
      const rows = state.configVersions[match[1]] ?? [];
      return send(
        res,
        200,
        rows.map(({ yaml: _yaml, ...row }) => row).sort((a, b) => b.version - a.version),
      );
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/config\/versions$/.exec(path)) &&
      req.method === "POST"
    ) {
      const org = match[1];
      const body = await readBody(req);
      const yamlText = String(body.yaml ?? "");
      if (!yamlText.includes("tenant:")) {
        return send(res, 422, { detail: "invalid config: tenant is required", pointer: "/tenant" });
      }
      return send(res, 201, storeConfigDraft(state, org, yamlText));
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/config\/versions\/(\d+)$/.exec(path)) &&
      req.method === "GET"
    ) {
      const row = (state.configVersions[match[1]] ?? []).find(
        (candidate) => candidate.version === Number(match[2]),
      );
      return row ? send(res, 200, row) : send(res, 404, { detail: "no such version" });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/config\/versions\/(\d+):publish$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      const [, org, ds, version] = match;
      const row = (state.configVersions[org] ?? []).find(
        (candidate) => candidate.version === Number(version),
      );
      if (!row) return send(res, 404, { detail: "no such version" });
      // Mirror configsvc.classify_tier for the studio-editable blocks:
      // comparisons/sources → C (train + full rebuild), blocking → B (match
      // rebuild), anything else keeps the tier-A single-job shape.
      const previousYaml = state.configs[org]?.yaml;
      const blockChanged = (name) => topBlock(row.yaml, name) !== topBlock(previousYaml, name);
      const tierCBlocks = [
        "sources",
        "comparisons",
        "standardization",
        "comparison_groups",
        "transforms",
        "replacement_dictionaries",
      ].filter(blockChanged);
      const tierC = tierCBlocks.length > 0;
      const tierB = !tierC && blockChanged("blocking");
      row.state = "published";
      row.tier = tierC ? "C" : tierB ? "B" : "A";
      row.published_at = "2026-09-27T12:05:00Z";
      state.configs[org] = { ...row };
      const dataset = datasetsFor(state, org)?.find((item) => item.name === ds);
      if (dataset) dataset.active_config_version = row.version;
      if (tierB) {
        return send(res, 200, {
          org,
          version: row.version,
          tier: "B",
          changed_blocks: ["blocking"],
          jobs_enqueued: ["01jmpublishmatchrebuild0j1"],
          published_by: "user:mock via key:mock",
          // Sent on EVERY publish arm: the field is not conditional
          // upstream, and a mock that omitted it on one tier would let a
          // consumer read `undefined` on exactly the path nothing tested.
          advisories: [
            "blocking key `email` reads `email`, which is 71% populated — an equality is never true of a NULL, so this rule cannot reach 50% of all pairs",
            // Two, not one: the field is a LIST and the studio renders every
            // entry, so a single-element fixture would never catch a consumer
            // that read `advisories[0]` and called it done.
            "at least 86 records share an `email` with another record (7412 rows carry 7326 distinct values) — a floor measured with no model, so the real count is usually higher",
          ],
        });
      }
      if (tierC) {
        const enqueued = publishJobs(state, org, row);
        return send(res, 200, {
          org,
          version: row.version,
          tier: "C",
          changed_blocks: tierCBlocks,
          jobs_enqueued: enqueued.map((job) => job.id),
          published_by: "user:mock via key:mock",
          // Sent on EVERY publish arm: the field is not conditional
          // upstream, and a mock that omitted it on one tier would let a
          // consumer read `undefined` on exactly the path nothing tested.
          advisories: [
            "blocking key `email` reads `email`, which is 71% populated — an equality is never true of a NULL, so this rule cannot reach 50% of all pairs",
            // Two, not one: the field is a LIST and the studio renders every
            // entry, so a single-element fixture would never catch a consumer
            // that read `advisories[0]` and called it done.
            "at least 86 records share an `email` with another record (7412 rows carry 7326 distinct values) — a floor measured with no model, so the real count is usually higher",
          ],
        });
      }
      return send(res, 200, {
        org,
        version: row.version,
        tier: "A",
        changed_blocks: ["thresholds"],
        jobs_enqueued: ["01jmpublishjob0000000000j1"],
        published_by: "user:mock via key:mock",
        // Sent on EVERY publish arm: the field is not conditional
        // upstream, and a mock that omitted it on one tier would let a
        // consumer read `undefined` on exactly the path nothing tested.
        advisories: [
          "blocking key `email` reads `email`, which is 71% populated — an equality is never true of a NULL, so this rule cannot reach 50% of all pairs",
          "at least 86 records share an `email` with another record (7412 rows carry 7326 distinct values) — a floor measured with no model, so the real count is usually higher",
        ],
      });
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/golden-records\/([^/:]+):unmerge$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      return answerUnmerge(req, res, match[1], match[2]);
    }

    const generated = generatedResponse(req.method, path);
    if (generated) return send(res, generated.status, generated.body);
    return send(res, 404, { detail: "not found" });
  })();
});

server.listen(PORT, () => {
  console.log(`mock-erserver listening on :${PORT}`);
});
