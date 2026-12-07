/**
 * Seed the full-stack tier's demo tenant: one org, its API keys, a published
 * config, the committed base_10 corpus resolved, and the BFF logins the e2e
 * specs use.
 *
 * Replaces the deleted `frontend/dev/seed.py`, which went with the Python tree
 * and left the full-stack tier dormant. Two things that script did are no
 * longer needed: the corpus generator (base_10 is committed) and training (the
 * committed model is what every pg/lake test scores against).
 *
 * It needs a stack that EXECUTES jobs, which since #645 means a cluster: the
 * kind stack `scripts/frontend-dev/fullstack-kind.sh` stands up (#1761). The
 * host dev stack (`make frontend-dev`) has no executor, so nothing there ever
 * claims a job; the wait below names that within two minutes instead of
 * timing out after fifteen.
 *
 * Idempotent: `POST /v1/orgs` is an upsert, the key mint is re-run, and
 * create-users.mjs upserts. Re-running produces a second delivery of the same
 * CSVs, which change detection records as unchanged.
 *
 * Usage: node dev/seed.mjs    (fullstack-kind.sh sets the environment; by
 * hand, source scripts/frontend-dev/env.sh first)
 */
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const DEV = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(DEV, "../..");
const STATE = join(DEV, ".state");

const need = (key) => {
  const value = process.env[key];
  if (!value) {
    throw new Error(`${key} is not set — source scripts/frontend-dev/env.sh first`);
  }
  return value;
};

const API = need("ERSERVER_BASE_URL");
const TOKEN = need("ER_OPERATOR_TOKEN");
const ORG = need("DEV_ORG");
// The dataset provisioning creates alongside the org; every seeded resource lives in it.
const DS = "default";
const CONFIG_DIR = need("CONFIG_DIR");
const DROP_DIR = need("DROP_DIR");
const LAKE_DIR = need("LAKE_DIR");

const ENGINE_DIR = process.env.ENGINE_DIR ?? join(STATE, "engine");
const SOURCES = ["crm", "billing", "webforms"];

// The paths the SERVER is told. On the host dev stack er-server shares this
// machine's filesystem, so a path is the same on both sides. On kind
// (fullstack-kind.sh) the server's pods see the shared volume at their own
// mount point, so `ER_SEED_SERVER_PATHS=<host dir>=<pod dir>` rewrites the
// host prefix: the seed writes under the host dir, and the org's env names
// the same files as the pods see them.
const [HOST_SHARED = "", SERVER_SHARED = ""] = (process.env.ER_SEED_SERVER_PATHS ?? "").split("=");
const server = (path) =>
  HOST_SHARED !== "" && path.startsWith(HOST_SHARED)
    ? `${SERVER_SHARED}${path.slice(HOST_SHARED.length)}`
    : path;

// The pods run as the image's `er` user (uid 1001), and a hostPath keeps the
// host's ownership, so everything the seed puts on the shared volume must be
// writable by anyone — the jobs write the lake into these directories. On the
// host stack this is harmless. A file a pod already owns (the TF snapshot
// `train` appended to, on a re-run) is left as the pod made it.
const share = (path, mode) => {
  try {
    chmodSync(path, mode);
  } catch (error) {
    if (error?.code !== "EPERM") throw error;
  }
};

const log = (message) => console.log(`==> ${message}`);

async function api(method, path, body, { raw = false } = {}) {
  const response = await fetch(`${API}${path}`, {
    method,
    headers: {
      Authorization: `Bearer ${TOKEN}`,
      ...(body === undefined ? {} : { "Content-Type": "application/json" }),
    },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  const text = await response.text();
  if (!response.ok) {
    throw new Error(`${method} ${path} -> ${String(response.status)}: ${text}`);
  }
  return raw || text === "" ? text : JSON.parse(text);
}

// ---------------------------------------------------------------- workspace
// The lake's catalog. A DuckDB file by default, beside its data. A tier that
// runs jobs in other processes than its reads passes a Postgres catalog in
// `ER_SEED_LAKE_CATALOG` instead (`postgres:<conninfo>`, the form DuckLake
// attaches): on a file catalog a read and a run lock each other out and the run
// fails with `open lake: database error` (#1742). The data stays on disk.
const LAKE_CATALOG = process.env.ER_SEED_LAKE_CATALOG ?? server(join(LAKE_DIR, "catalog.ducklake"));

for (const dir of [CONFIG_DIR, DROP_DIR, LAKE_DIR, join(LAKE_DIR, "data"), ENGINE_DIR]) {
  mkdirSync(dir, { recursive: true });
  share(dir, 0o777);
}

const configPath = join(CONFIG_DIR, `${ORG}.yaml`);
const configYaml = readFileSync(join(REPO, "rust/crates/er-cli/tests/fixtures/test.yaml"), "utf8");
writeFileSync(configPath, configYaml);
share(configPath, 0o666);

const modelPath = join(ENGINE_DIR, "model_test_v1.json");
const tfPath = join(ENGINE_DIR, "model_test_v1.tf.csv");
const lexiconPath = join(ENGINE_DIR, "nickname_variants.csv");
copyFileSync(join(REPO, "fixtures/static/model_test_v1.json"), modelPath);
copyFileSync(join(REPO, "fixtures/static/model_test_v1.tf.csv"), tfPath);
copyFileSync(join(REPO, "rust/crates/er-cli/tests/fixtures/nickname_variants.csv"), lexiconPath);
for (const file of [modelPath, tfPath, lexiconPath]) share(file, 0o666);

for (const source of SOURCES) {
  const dropped = join(DROP_DIR, `${source}.csv`);
  copyFileSync(join(REPO, `fixtures/static/base_10/base/${source}.csv`), dropped);
  share(dropped, 0o666);
}

// A second delivery, staged for the SPECS rather than for the seed run.
// `fix-your-data.spec.ts` uploads these through the UI to exercise a real
// incremental delivery with receipts, and reads them from
// `.state/seed/corpus/batch/` — a path the deleted `seed.py` produced with its
// corpus generator. The committed `incremental_batch` fixture is the same
// delivery E7 used, and its header is byte-identical to base_10's, so the
// declared source mapping accepts it unchanged.
const batchDir = join(STATE, "seed", "corpus", "batch");
mkdirSync(batchDir, { recursive: true });
for (const source of SOURCES) {
  copyFileSync(
    join(REPO, `fixtures/static/incremental_batch/batch/${source}.csv`),
    join(batchDir, `${source}.csv`),
  );
}
log(`workspace ready under ${STATE}`);

// ---------------------------------------------------------------------- org
//
// `config_path` is sent at the top level AND as `env.ER_CONFIG_PATH`, and they
// must agree. The two are stored independently (`upsert_byo` takes them as
// separate arguments) and nothing validates them: publish writes the YAML to
// the COLUMN, while the dispatcher reads the path out of ENV. Point them at
// different files and every publish silently never takes effect. Tracked as a
// follow-up; until it is guarded, this is the invariant a caller has to keep.
await api("POST", "/v1/orgs", {
  name: ORG,
  config_path: server(configPath),
  drop_root: server(DROP_DIR),
  env: {
    ER_CONFIG_PATH: server(configPath),
    ER_LAKE_CATALOG: LAKE_CATALOG,
    ER_LAKE_DATA_PATH: server(join(LAKE_DIR, "data")),
    ER_MODEL_PATH: server(modelPath),
    ER_TF_PATH: server(tfPath),
    ER_LEXICON_PATH: server(lexiconPath),
    ER_MODEL_VERSION: "v0001",
    ER_TF_SNAPSHOT_ID: "01JWMDTFSNAP00000000000001",
  },
});
log(`org ${ORG} upserted (starter model seeded from ER_MODEL_PATH)`);

// Creating an org converges its `default` dataset inline, and everything
// below addresses that dataset. Wait for it rather than assuming it: if the
// converge ever stops happening at create time, every request after this
// point would 404 on the dataset and the failure would read as a routing
// bug a long way from its cause.
for (let i = 0; ; i += 1) {
  const ds = await api("GET", `/v1/orgs/${ORG}/datasets/${DS}`).catch(() => null);
  if (ds?.state === "active") {
    log(`dataset ${ORG}/${DS} is active (${ds.entity_type})`);
    break;
  }
  if (i >= 60) {
    throw new Error(
      `dataset ${ORG}/${DS} never became active (last state: ${ds?.state ?? "absent"})`,
    );
  }
  await new Promise((resolve) => setTimeout(resolve, 1000));
}

// --------------------------------------------------------------------- keys
const keys = {};
for (const role of ["admin", "steward", "viewer"]) {
  const minted = await api("POST", `/v1/orgs/${ORG}/api-keys`, { role });
  keys[role] = { id: minted.id, key: minted.key };
}
const keysPath = join(STATE, "keys.json");
writeFileSync(keysPath, `${JSON.stringify({ org: ORG, keys }, null, 2)}\n`);
log(`minted ${String(Object.keys(keys).length)} api keys -> .state/keys.json`);

// --------------------------------------------------------------------- wait
// The full vocabulary is queued, dispatching, running, succeeded, failed,
// canceling, canceled (entities/job/entity.yaml). Waiting is defined as "not
// terminal" rather than listing the in-flight states, so a new intermediate
// state cannot make this loop exit early and declare success.
const TERMINAL = new Set(["succeeded", "failed", "canceled"]);

// How long every unfinished job may sit `queued`, with nothing changing, before
// the wait says why. On a stack with an executor a queued job is claimed
// within one dispatcher poll; on the host dev stack nothing ever claims one
// (#645), and the old fifteen-minute timeout reported that as slowness.
const UNCLAIMED_MS = 120_000;

/** Wait until every job on the dataset is terminal; throw if any failed. */
async function settle(what) {
  const deadlineMs = Date.now() + 15 * 60 * 1000;
  let seen = "";
  let changedAt = Date.now();
  for (;;) {
    // `{ "jobs": [...] }`, not `items` — list_jobs wraps under its own key.
    const jobs = (await api("GET", `/v1/orgs/${ORG}/datasets/${DS}/jobs`)).jobs ?? [];
    const pending = jobs.filter((job) => !TERMINAL.has(job.state));
    if (jobs.length > 0 && pending.length === 0) {
      const failed = jobs.filter((job) => job.state === "failed");
      if (failed.length > 0) {
        const detail = failed
          .map((job) => `${job.kind}: ${job.error_class ?? "?"} ${job.error_detail ?? ""}`)
          .join("\n  ");
        throw new Error(`${what} did not succeed:\n  ${detail}`);
      }
      return jobs;
    }
    const now = JSON.stringify(jobs.map((job) => [job.id, job.state]));
    if (now !== seen) {
      seen = now;
      changedAt = Date.now();
    }
    if (
      pending.length > 0 &&
      pending.every((job) => job.state === "queued") &&
      Date.now() - changedAt > UNCLAIMED_MS
    ) {
      throw new Error(
        `${what}: nothing has claimed a job in ${String(UNCLAIMED_MS / 1000)}s ` +
          `(${pending.map((job) => `${job.kind}:queued`).join(", ")}). This stack has no ` +
          "executor — since #645 jobs run only as Kubernetes Jobs, so the host dev stack " +
          "(make frontend-dev) cannot settle a seed. Run the tier on kind: " +
          "make frontend-fullstack (#1761).",
      );
    }
    if (Date.now() > deadlineMs) {
      throw new Error(
        `${what}: jobs did not settle in 15 minutes: ${JSON.stringify(
          jobs.map((job) => ({ kind: job.kind, state: job.state })),
        )}`,
      );
    }
    const waiting = pending.map((job) => `${job.kind}:${job.state}`).join(", ");
    log(`waiting for ${String(pending.length)} job(s): ${waiting || "queue to appear"}`);
    await new Promise((done) => setTimeout(done, 3000));
  }
}

// ------------------------------------------------------------------- corpus
//
// The first resolve is an operator `run_all_full`, submitted before any config
// is published, and the ordering is forced rather than chosen.
//
// Publishing a config is tier C on a first version, so it enqueues a `train`
// AND a `run_all_full`. That rebuild is publish-triggered, which means W0.3 sets
// `skip_ingest` on it — so it does NOT read the drop directory, and on a brand
// new org both jobs fail for want of a corpus ("build lake.main.int_std_records"
// / "Table with name int_std_records does not exist"). The other direction is
// just as closed: `POST /imports` is the route that does ingest, and
// `delivery_preconditions` refuses it until a config is already published.
//
// An operator-submitted `run_all_full` is not publish-triggered, so it ingests
// the org's `drop_root` — exactly what the kind probe's pipeline phase submits
// (scripts/check_kind.sh). This used to be `cargo run -p er-cli -- run-all`
// against the lake files on the host, which needed a Rust build on the host
// and a lake path both sides could open; through the job route it is the
// product's own path, and the host needs neither.
await api("POST", `/v1/orgs/${ORG}/datasets/${DS}/jobs`, { kind: "run_all_full" });
log("submitted the corpus run (run_all_full over base_10)");
await settle("the corpus run");
log("base_10 resolved into the lake");

// ------------------------------------------------------------------- config
// Publishing is what makes the config ACTIVE, which the upload path and the
// config studio both require. Tier C on a first version, so it enqueues a
// `train` alongside the `run_all_full` rebuild — both of which now have the
// corpus the first run resolved.
const created = await api("POST", `/v1/orgs/${ORG}/datasets/${DS}/config/versions`, {
  yaml: configYaml,
});
const { version } = created;
if (typeof version !== "number") {
  throw new Error(`config version create returned no version: ${JSON.stringify(created)}`);
}
await api("POST", `/v1/orgs/${ORG}/datasets/${DS}/config/versions/${String(version)}/publish`, {});
log(`config v${String(version)} published (enqueued the first run)`);

const jobs = await settle("the seed run");
log(`${String(jobs.length)} job(s) succeeded`);

// -------------------------------------------------------------- bff identities
const users = spawnSync("node", [join(DEV, "create-users.mjs"), keysPath], {
  cwd: join(REPO, "frontend"),
  stdio: "inherit",
  env: process.env,
});
if (users.status !== 0) {
  throw new Error(`create-users.mjs exited ${String(users.status)}`);
}

// ------------------------------------------------------------------ expected
//
// Ground truth from the committed fixture, not from what the run just produced:
// the point of `.state/expected.json` is to be an independent statement of the
// right answer, so a spec asserting against it can fail when the engine is
// wrong. Entity LABELS (E1, E2, …) are the fixture's own, not the run's minted
// ids — a spec compares the PARTITION, never the identifiers.
const membership = readFileSync(
  join(REPO, "fixtures/static/base_10/expected/base/membership.csv"),
  "utf8",
)
  .trim()
  .split("\n")
  .slice(1)
  .map((line) => line.split(","));
const clusters = {};
for (const [, sourceSystem, sourceRecordId, entityLabel] of membership) {
  (clusters[entityLabel] ??= []).push(`${sourceSystem}:${sourceRecordId}`);
}
// The shape is the specs' `Expected` interface — `{ org, metrics: { records,
// entities, duplicate_groups } }` — and `metrics` is read as a FLOOR, not an
// equality: login-dashboard.spec.ts asserts the live count is >= this, because
// the tenant is long-lived and every e2e pass appends to it. Deriving the floor
// from the committed fixture rather than from the run that just happened is
// what makes it an independent statement of the right answer.
//
// `duplicate_groups` is entities with more than one member, which is how the
// engine counts them (base_10: 9 of 10, the singleton being crm:C008).
const clusterMembers = Object.values(clusters);
const expected = {
  org: ORG,
  // The corpus belongs to a dataset, not to the org: an org can hold several
  // and they resolve independently, so a consumer of this file has to know
  // which one these numbers describe.
  dataset: DS,
  metrics: {
    records: membership.length,
    entities: clusterMembers.length,
    duplicate_groups: clusterMembers.filter((members) => members.length > 1).length,
  },
  corpus: "base_10",
  clusters: Object.fromEntries(
    Object.entries(clusters).map(([label, members]) => [label, members.sort()]),
  ),
};
writeFileSync(join(STATE, "expected.json"), `${JSON.stringify(expected, null, 2)}\n`);
log(
  `expected.json written: ${String(expected.metrics.records)} records in ` +
    `${String(expected.metrics.entities)} entities ` +
    `(${String(expected.metrics.duplicate_groups)} duplicate groups)`,
);

log("seed complete — `cd frontend && corepack pnpm dev`, or `make frontend-e2e`");
