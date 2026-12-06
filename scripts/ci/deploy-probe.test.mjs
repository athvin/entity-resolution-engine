// Self-test for deploy-probe.mjs's pure parts. deploy-probe.sh runs this
// BEFORE launching the probe: a detector breaks by noticing nothing, and a
// probe that cannot find a page's assets or build id would report a clean
// deploy it never measured.
//
//   node --test scripts/ci/deploy-probe.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { dropColumn, exitCodeFor, extractAssets, extractBuildId, summarize, synthCrmCsv } from "./deploy-probe.mjs";

// The shape of a real App Router page from er-web (dev `ci`, 2026-12-05):
// assets as src/href attributes, the build id escaped inside the flight data.
const PAGE = `<!DOCTYPE html><html><head>
<link rel="stylesheet" href="/_next/static/chunks/3mexlcg5vlh9u.css" data-precedence="next"/>
<link rel="preload" as="script" href="/_next/static/chunks/1sh0-0uh4x1jg.js"/>
</head><body>
<script src="/_next/static/chunks/turbopack-077hmtqrhcoji.js" async=""></script>
<script src="/_next/static/chunks/1sh0-0uh4x1jg.js" async=""></script>
<img src="/icon.svg"/>
<script>self.__next_f.push([1,"0:{\\"P\\":null,\\"b\\":\\"HI-XxwaieklYzGQN2ZFGk\\"}\\n29:I[6"])</script>
</body></html>`;

test("extractAssets finds every /_next/static reference once, and nothing else", () => {
  assert.deepEqual(extractAssets(PAGE), [
    "/_next/static/chunks/1sh0-0uh4x1jg.js",
    "/_next/static/chunks/3mexlcg5vlh9u.css",
    "/_next/static/chunks/turbopack-077hmtqrhcoji.js",
  ]);
  assert.deepEqual(extractAssets("<html><body>no assets</body></html>"), []);
});

test("extractBuildId reads the escaped flight-data form, and the raw form", () => {
  assert.equal(extractBuildId(PAGE), "HI-XxwaieklYzGQN2ZFGk");
  assert.equal(extractBuildId(`{"b":"raw-id-1"}`), "raw-id-1");
  assert.equal(extractBuildId("<html></html>"), null);
});

test("dropColumn removes the named column from every line", () => {
  const csv = "a,persona_id,b\n1,P1,2\n3,P2,4\n";
  assert.equal(dropColumn(csv, "persona_id"), "a,b\n1,2\n3,4\n");
  assert.equal(dropColumn(csv, "absent"), csv);
});

test("synthCrmCsv is deterministic, sized, and in the crm source's columns", () => {
  const a = synthCrmCsv(500);
  assert.equal(a, synthCrmCsv(500));
  const lines = a.trimEnd().split("\n");
  assert.equal(lines.length, 501);
  assert.equal(lines[0], "crm_id,first_name,last_name,email_address,phone,street_address,city,state,zip,dob,last_modified");
  assert.ok(lines.slice(1).every((l) => l.split(",").length === 11));
  assert.notEqual(synthCrmCsv(500, 7), a);
});

const base = {
  tally: { doc: { ok: 10, fail: 0 }, asset: { ok: 40, fail: 0 } },
  failures: [],
  builds: [
    { id: "old", first: "2026-12-05T00:00:00Z", last: "2026-12-05T00:01:00Z", documents: 5 },
    { id: "new", first: "2026-12-05T00:01:01Z", last: "2026-12-05T00:02:00Z", documents: 5 },
  ],
  streams: [{ ok: true, builds: ["old", "new"] }],
  runs: [{ state: "succeeded", builds: ["old"] }],
  start: "2026-12-05T00:00:00Z",
  end: "2026-12-05T00:02:00Z",
};

test("summarize passes only with zero failures and two builds seen", () => {
  const v = summarize(base);
  assert.equal(v.outcome, "pass");
  assert.equal(exitCodeFor(v), 0);
  assert.equal(v.window.seconds, 120);
  assert.equal(v.streamSpannedFlip, true);
  assert.equal(v.runSpannedFlip, false);
});

test("summarize calls one build inconclusive, never a pass", () => {
  const v = summarize({ ...base, builds: [base.builds[0]] });
  assert.equal(v.outcome, "inconclusive");
  assert.equal(exitCodeFor(v), 3);
});

test("summarize fails on a failed request, a broken stream, or a run that did not succeed", () => {
  const failedRequest = summarize({ ...base, tally: { ...base.tally, held: { ok: 3, fail: 2 } }, failures: [{ check: "held" }, { check: "held" }] });
  assert.equal(failedRequest.outcome, "fail");
  assert.match(failedRequest.reason, /2 failed request/);

  const brokenStream = summarize({ ...base, streams: [{ ok: false, builds: ["old"] }] });
  assert.equal(brokenStream.outcome, "fail");
  assert.match(brokenStream.reason, /broken stream/);

  const failedRun = summarize({ ...base, runs: [{ state: "failed", builds: ["old", "new"] }] });
  assert.equal(failedRun.outcome, "fail");
  assert.equal(exitCodeFor(failedRun), 1);

  // A failure with only one build seen is still a failure, not inconclusive.
  const failedOneBuild = summarize({ ...base, builds: [base.builds[0]], tally: { doc: { ok: 1, fail: 1 } }, failures: [{}] });
  assert.equal(failedOneBuild.outcome, "fail");
});

test("a stream opened before the first page read did not span a build change", () => {
  // pass-1 in dev `ci`: the stream opened while no page had been read, so its
  // builds were [null, "ArC9…"] and the report said it spanned a change that
  // one build and no flip mark cannot show.
  const oneBuild = { ...base, builds: [base.builds[0]] };
  const v = summarize({ ...oneBuild, streams: [{ ok: false, builds: [null, "old"] }], runs: [{ state: "succeeded", builds: [null, "old"] }] });
  assert.equal(v.streamSpannedFlip, false);
  assert.equal(v.runSpannedFlip, false);
  assert.equal(summarize({ ...oneBuild, streams: [{ ok: true, builds: [null, "old", "new"] }] }).streamSpannedFlip, true);
});

test("summarize caps the failure list and says how many it dropped", () => {
  const failures = Array.from({ length: 75 }, (_, i) => ({ i }));
  const v = summarize({ ...base, tally: { doc: { ok: 0, fail: 75 } }, failures });
  assert.equal(v.failures.length, 50);
  assert.equal(v.failuresTruncated, 25);
});

test("renderReport names the outcome, every check, and each failure", async () => {
  const { renderReport } = await import("./deploy-probe.mjs");
  const v = summarize({ ...base, tally: { ...base.tally, held: { ok: 1, fail: 1 } }, failures: [{ t: "T", check: "held", target: "/_next/static/chunks/a.js", status: 404, build: "old" }] });
  const md = renderReport(v);
  assert.match(md, /❌ Deploy probe: fail/);
  assert.match(md, /\| held \| 1 \| 1 \|/);
  assert.match(md, /a\.js → 404/);
  assert.match(renderReport(summarize(base)), /✅ Deploy probe: pass/);
});

test("parseMarks keeps well-formed lines and drops the rest", async () => {
  const { parseMarks } = await import("./deploy-probe.mjs");
  const marks = parseMarks("2026-12-05T00:00:30Z deploy-inactive\nnot a mark\n2026-12-05T00:01:00Z flip\n2026-12-05T00:02:00Z Bad Name\n");
  assert.deepEqual(marks, [
    { t: "2026-12-05T00:00:30Z", name: "deploy-inactive" },
    { t: "2026-12-05T00:01:00Z", name: "flip" },
  ]);
});

test("a flip mark proves the crossing even when both colours ran one web build", async () => {
  const { phaseAt } = await import("./deploy-probe.mjs");
  const marks = [
    { t: "2026-12-05T00:00:30Z", name: "deploy-inactive" },
    { t: "2026-12-05T00:01:00Z", name: "flip" },
    { t: "2026-12-05T00:01:30Z", name: "retire" },
  ];
  const oneBuild = { ...base, builds: [base.builds[0]], streams: [{ ok: true, start: "2026-12-05T00:00:10Z", end: "2026-12-05T00:01:50Z", builds: ["old"] }], runs: [{ state: "succeeded", submitted: "2026-12-05T00:00:40Z", finished: "2026-12-05T00:00:55Z", builds: ["old"] }] };
  assert.equal(summarize(oneBuild).outcome, "inconclusive");
  const v = summarize({ ...oneBuild, marks });
  assert.equal(v.outcome, "pass");
  assert.equal(v.streamSpannedFlip, true);
  assert.equal(v.runSpannedFlip, false, "a run that finished before the flip did not span it");
  assert.equal(phaseAt(marks, "2026-12-05T00:00:00Z"), "before-deploy");
  assert.equal(phaseAt(marks, "2026-12-05T00:01:10Z"), "flip");
  const failed = summarize({ ...oneBuild, marks, tally: { doc: { ok: 1, fail: 1 } }, failures: [{ t: "2026-12-05T00:01:40Z", check: "doc" }] });
  assert.equal(failed.failures[0].phase, "retire");
});

test("runs as main through a symlink, as a ConfigMap mounts it", async () => {
  // A ConfigMap volume exposes each key as a symlink into `..data/`. Node
  // resolves the symlink for import.meta.url, so a main-check comparing it
  // with argv[1] was false in the cluster and the probe exited 0 having done
  // nothing at all — the one failure mode that reads as a pass.
  const { mkdtempSync, mkdirSync, copyFileSync, symlinkSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const { join: j } = await import("node:path");
  const { spawnSync } = await import("node:child_process");
  const dir = mkdtempSync(j(tmpdir(), "probe-cm-"));
  mkdirSync(j(dir, "..data"));
  copyFileSync(new URL("./deploy-probe.mjs", import.meta.url), j(dir, "..data", "deploy-probe.mjs"));
  symlinkSync(j("..data", "deploy-probe.mjs"), j(dir, "deploy-probe.mjs"));
  const verdict = JSON.stringify(summarize({ ...base, tally: { doc: { ok: 1, fail: 1 } }, failures: [{ check: "doc" }] }));
  const r = spawnSync(process.execPath, [j(dir, "deploy-probe.mjs"), "report", verdict], { encoding: "utf8", env: { ...process.env, GITHUB_STEP_SUMMARY: "" } });
  assert.match(r.stdout, /Deploy probe: fail/, `stdout=${r.stdout} stderr=${r.stderr}`);
  assert.equal(r.status, 1);
});
