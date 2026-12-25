// Self-test for deploy-probe.mjs's pure parts. deploy-probe.sh runs this
// BEFORE launching the probe: a detector breaks by noticing nothing, and a
// probe that cannot find a page's assets or build id would report a clean
// deploy it never measured.
//
//   node --test scripts/ci/deploy-probe.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import http from "node:http";
import { createServer } from "node:http";
import https from "node:https";

import { checkCustomerDataset, dropColumn, exitCodeFor, extractAssets, extractBuildId, judge, KNOWN_GAPS, readAssistant, renderReport, requestTransport, revokeAssistantSession, revokeStaleKeys, summarize, synthCrmCsv } from "./deploy-probe.mjs";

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

test("the Rust customer probe reads the named dataset with the canary key", async () => {
  let name = "default";
  const server = createServer((req, res) => {
    assert.equal(req.url, "/v1/orgs/deploy-canary/datasets/default");
    assert.equal(req.headers.authorization, "Bearer fixture-key");
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ name }));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const base = `http://127.0.0.1:${server.address().port}`;
    assert.deepEqual(await checkCustomerDataset(base, "deploy-canary", "fixture-key"), { status: 200 });
    name = "other";
    assert.ok((await checkCustomerDataset(base, "deploy-canary", "fixture-key")).error);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test("public probe requests select HTTPS and refuse other protocols", () => {
  assert.equal(requestTransport("https://dupezero.com"), https);
  assert.equal(requestTransport("http://er-web:3000"), http);
  assert.throws(() => requestTransport("file:///etc/passwd"), /unsupported protocol/);
});

test("setup revokes only live stale keys in the canary org", async () => {
  const revoked = [];
  const server = createServer((req, res) => {
    assert.equal(req.headers.authorization, "Bearer operator");
    if (req.method === "GET") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ keys: [{ id: "live", revoked_at: null }, { id: "old", revoked_at: "2026-01-01T00:00:00Z" }] }));
    } else {
      assert.equal(req.method, "DELETE");
      revoked.push(req.url);
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ revoked: true }));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const base = `http://127.0.0.1:${server.address().port}`;
    assert.equal(await revokeStaleKeys(base, "deploy-canary", "operator"), 1);
    assert.deepEqual(revoked, ["/v1/orgs/deploy-canary/api-keys/live"]);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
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

test("a probe key left live fails the verdict even when every request passed", () => {
  const v = summarize(base);
  assert.equal(exitCodeFor({ ...v, keyRevoked: false }), 1);
  assert.equal(exitCodeFor({ ...v, keyRevoked: true }), 0);
  const judged = judge({ ...v, keyRevoked: false });
  assert.equal(judged.outcome, "fail");
  assert.match(renderReport(judged), /probe key was not revoked/);
});

test("flip-back acceptance requires export, run and assistant to cross it and the candidate to return", () => {
  const marks = [
    { t: second(50), name: "flip" },
    { t: second(70), name: "flip-back" },
    { t: second(90), name: "flip-restored" },
  ];
  const proof = {
    ...base,
    marks,
    streams: [{ ok: true, start: second(10), end: second(100), builds: ["old", "new"] }],
    runs: [{ state: "succeeded", submitted: second(20), finished: second(80), builds: ["old", "new"] }],
    assistantStreams: [{ ok: true, start: second(60), end: second(75), builds: ["old", "new"] }],
    expectFlipBack: true,
  };
  const passed = summarize(proof);
  assert.equal(passed.outcome, "pass");
  assert.equal(passed.flipBackVerified, true);
  assert.match(renderReport(passed), /assistantCrossedFlipBack=yes/);
  const missingAssistant = summarize({ ...proof, assistantStreams: [] });
  assert.equal(missingAssistant.outcome, "inconclusive");
  assert.match(missingAssistant.reason, /assistantCrossedFlipBack/);
  const brokenAssistant = judge(summarize({ ...proof, assistantStreams: [{ ok: false, start: second(60), end: second(75) }] }), [1585, 1586]);
  assert.equal(brokenAssistant.outcome, "fail", "an open export known gap cannot excuse an assistant failure");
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

// ------------------------------------------------------------ known gaps (#1578)

// The phases deploy.yml marks, in order, one minute of deploy.
const MARKS = [
  { t: "2026-12-05T00:00:20Z", name: "deploy-inactive" },
  { t: "2026-12-05T00:00:40Z", name: "smoke" },
  { t: "2026-12-05T00:00:50Z", name: "cutover" },
  { t: "2026-12-05T00:00:52Z", name: "flip" },
  { t: "2026-12-05T00:01:30Z", name: "retire" },
];
const second = (s) => new Date(Date.parse("2026-12-05T00:00:00Z") + s * 1000).toISOString();
const fail = (s, check, status, error = null, target = "/_next/static/chunks/old.css") => ({ t: second(s), check, target, status, error, build: "old" });
/** A deploy the gaps cover: held CSS 404 from the flip on (S4), the download cut at the retire (S3). */
function gappy(extra = {}) {
  const failures = [...Array.from({ length: 60 }, (_, i) => fail(60 + i, "held", 404)), ...(extra.failures ?? [])];
  return summarize({
    ...base,
    marks: MARKS,
    tally: { ...base.tally, held: { ok: 9, fail: failures.length } },
    failures,
    streams: [{ ok: false, start: second(5), end: second(115), error: "ECONNRESET", builds: ["old", "new"] }, ...(extra.streams ?? [])],
    runs: extra.runs ?? base.runs,
  });
}

test("summarize groups EVERY failure by check and phase, past the 50-row cap", () => {
  const v = gappy();
  assert.equal(v.failures.length, 50);
  assert.deepEqual(
    v.failureGroups.map((g) => [g.check, g.status, g.phase, g.count]),
    [
      ["held", 404, "flip", 30],
      ["held", 404, "retire", 30],
    ],
  );
  assert.equal(v.streams[0].phase, "retire", "a stream's phase is where it ended");
});

test("known gaps excuse their failures only while their tickets are open", () => {
  const v = gappy();
  assert.equal(v.outcome, "fail");
  const both = judge(v, [1585, 1586]);
  assert.equal(both.outcome, "known-gaps");
  assert.equal(exitCodeFor(both), 0);
  assert.match(both.reason, /#1586/);
  // The S4 fix merged and closed #1586, and the 404s are still there: red.
  const s4Closed = judge(v, [1585]);
  assert.equal(s4Closed.outcome, "fail");
  assert.equal(exitCodeFor(s4Closed), 1);
  assert.match(s4Closed.reason, /^60 failed request\(s\) that no open known-gap ticket covers/);
  assert.equal(judge(v, []).outcome, "fail");
  // A lookup that failed is passed as no ticket at all.
  assert.match(judge(v, [1586]).reason, /1 broken stream/);
});

test("an unexcused failure beside the known gaps fails the deploy, and is the one named", () => {
  const v = judge(gappy({ failures: [fail(70, "healthz", 502, null, "/api/healthz")] }), [1585, 1586]);
  assert.equal(v.outcome, "fail");
  assert.match(v.reason, /^1 failed request\(s\) that no open known-gap ticket covers \(more excused by #1586, #1585\)$/);
  assert.equal(v.failureGroups.find((g) => g.check === "healthz").excused, false);
});

test("a known gap is no wider than the symptom it was measured on", () => {
  const open = [1585, 1586];
  const lone = (failures, streams = [], runs = base.runs) =>
    judge(summarize({ ...base, marks: MARKS, tally: { held: { ok: 1, fail: failures.length } }, failures, streams, runs }), open);
  // S4 is a 404 on a static asset from the cutover on. Not before it, not a
  // 5xx, not a refused connection, not a document.
  assert.equal(lone([fail(45, "held", 404)]).outcome, "fail", "404 in smoke, before any cutover");
  assert.equal(lone([fail(70, "held", 500)]).outcome, "fail", "a 5xx is not skew");
  assert.equal(lone([fail(70, "asset", 0, "ECONNREFUSED")]).outcome, "fail", "a refused connection is not skew");
  assert.equal(lone([fail(70, "doc", 404, null, "/login")]).outcome, "fail", "a document is not an asset");
  assert.equal(lone([fail(70, "asset", 404)]).outcome, "known-gaps", "a fresh page's asset routed to the old pod mid-flip");
  // S3's retire is a stream that broke at or after the retire. Not during
  // the flip, and not after a rollback mark the phase order does not know.
  const brokeAt = (s) => [{ ok: false, start: second(5), end: second(s), error: "ECONNRESET", builds: ["old"] }];
  assert.equal(lone([], brokeAt(60)).outcome, "fail", "broken at the flip");
  assert.equal(lone([], brokeAt(100)).outcome, "known-gaps");
  const flipBack = judge(summarize({ ...base, marks: [...MARKS, { t: second(95), name: "flip-back" }], streams: brokeAt(100) }), open);
  assert.equal(flipBack.outcome, "fail", "phases after a flip-back are never excused");
  assert.equal(lone([], [], [{ state: "failed", finished: second(100), builds: ["old"] }]).outcome, "fail", "no gap covers a failed run");
});

test("every known gap names a ticket, a why, and exactly one kind of failure", () => {
  for (const k of KNOWN_GAPS) {
    assert.ok(Number.isInteger(k.ticket) && k.ticket > 0, `ticket of ${k.gap}`);
    assert.ok(k.why.length > 20, `why of #${String(k.ticket)}`);
    assert.equal(["group", "stream", "run"].filter((kind) => typeof k[kind] === "function").length, 1, `#${String(k.ticket)}`);
  }
});

test("a verdict with no failure groups excuses nothing", () => {
  const { failureGroups: _, ...old } = gappy({ streams: [] });
  const v = judge({ ...old, streams: [] }, [1585, 1586]);
  assert.equal(v.outcome, "fail");
  assert.match(v.reason, /^60 failed request/);
});

test("known gaps with no crossing observed are inconclusive, never a pass", () => {
  const noFlip = MARKS.filter((m) => m.name !== "flip");
  const v = judge(summarize({ ...base, builds: [base.builds[0]], marks: noFlip, streams: [{ ok: false, start: second(5), end: second(100), error: "ECONNRESET", builds: ["old"] }] }), [1585]);
  assert.equal(v.outcome, "inconclusive");
  assert.equal(exitCodeFor(v), 3);
});

test("pass-1 as measured: the retire's cut is #1585's gap while it is open, red once it closes", () => {
  // dev `ci`, 2026-12-06, a real merge deploy: one web build, 15/15 runs,
  // and one download reset by the retire at 04:21:32 that surfaced at the
  // drain (04:27:50). The marks are the ones deploy.yml now makes.
  const marks = [
    { t: "2026-12-06T04:20:10.000Z", name: "deploy-inactive" },
    { t: "2026-12-06T04:21:05.000Z", name: "smoke" },
    { t: "2026-12-06T04:21:20.000Z", name: "cutover" },
    { t: "2026-12-06T04:21:21.000Z", name: "flip" },
    { t: "2026-12-06T04:21:32.000Z", name: "retire" },
  ];
  const v = summarize({
    tally: { doc: { ok: 813, fail: 0 }, asset: { ok: 15038, fail: 0 }, held: { ok: 1810, fail: 0 }, healthz: { ok: 813, fail: 0 }, v1: { ok: 324, fail: 0 }, "v1-lake": { ok: 149, fail: 0 } },
    failures: [],
    builds: [{ id: "ArC9n5hbHFrwxeDcGTTXT", first: "2026-12-06T04:11:58.140Z", last: "2026-12-06T04:25:30.632Z", documents: 813 }],
    streams: [{ start: "2026-12-06T04:11:57.604Z", end: "2026-12-06T04:27:50.543Z", bytes: 10946737, expected: null, ok: false, error: "ECONNRESET", builds: [null, "ArC9n5hbHFrwxeDcGTTXT"], status: 200 }],
    runs: Array.from({ length: 15 }, () => ({ state: "succeeded", builds: ["ArC9n5hbHFrwxeDcGTTXT"] })),
    marks,
    start: "2026-12-06T04:11:57.604Z",
    end: "2026-12-06T04:27:52.546Z",
  });
  assert.equal(judge(v, [1585, 1586]).outcome, "known-gaps");
  assert.equal(judge(v, [1586]).outcome, "fail");
  // Without marks (how pass-1 actually ran) the break has no phase to place
  // it in, so nothing excuses it.
  assert.equal(judge(summarize({ ...v, marks: [], failures: [] }), [1585, 1586]).outcome, "fail");
});

test("renderReport shows each known gap, and says so when its ticket closed", () => {
  const md = renderReport(judge(gappy(), [1585]));
  assert.match(md, /❌ Deploy probe: fail/);
  assert.match(md, /#1585 S3 retire without drain: 1 broken stream\(s\)\. Excused while the ticket is open\./);
  assert.match(md, /#1586 S4 static-asset skew: 60 failed request\(s\)\. \*\*Not excused/);
  assert.match(md, /\| held \| 404 — known gap #1586, NOT excused \(ticket closed\) \| flip \| 30 \|/);
  assert.match(renderReport(judge(gappy(), [1585, 1586])), /⚠️ Deploy probe: known-gaps/);
});

test("report reads its verdict from a file and its open tickets from PROBE_OPEN_TICKETS", async () => {
  const { mkdtempSync, writeFileSync: write } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const { join: j } = await import("node:path");
  const { spawnSync } = await import("node:child_process");
  const file = j(mkdtempSync(j(tmpdir(), "probe-verdict-")), "verdict.json");
  write(file, JSON.stringify(gappy()));
  const script = new URL("./deploy-probe.mjs", import.meta.url).pathname;
  const run = (open) => spawnSync(process.execPath, [script, "report", file], { encoding: "utf8", env: { ...process.env, GITHUB_STEP_SUMMARY: "", PROBE_OPEN_TICKETS: open } });
  assert.equal(run(" 1585 1586").status, 0);
  assert.equal(run("1586").status, 1);
  assert.equal(run("").status, 1);
  const tickets = spawnSync(process.execPath, [script, "known-tickets"], { encoding: "utf8" });
  assert.deepEqual(tickets.stdout.trim().split("\n").map(Number).sort(), [...new Set(KNOWN_GAPS.map((k) => k.ticket))].sort());
});

test("assistant SSE reports an open response, counts events and requires done", async () => {
  const srv = createServer((req, res) => {
    assert.equal(req.method, "POST");
    assert.equal(req.headers.cookie, "er_session=viewer-token");
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.write('event: text\ndata: {"delta":"hello"}\n\n');
    setTimeout(() => res.end('event: done\ndata: {"stop_reason":"end_turn"}\n\n'), 20);
  });
  await new Promise((resolve) => srv.listen(0, "127.0.0.1", resolve));
  try {
    let opened = false;
    const result = await readAssistant(`http://127.0.0.1:${srv.address().port}/assistant`, {
      headers: { cookie: "er_session=viewer-token" },
      payload: { messages: [{ role: "user", content: "hello" }] },
      onOpen: () => { opened = true; },
    });
    assert.equal(opened, true);
    assert.equal(result.ok, true, String(result.error));
    assert.equal(result.events, 2);
    assert.equal(result.textBytes, 5);
    assert.equal(result.done, true);
  } finally {
    await new Promise((resolve) => srv.close(resolve));
  }
});

test("assistant error events fail and the short-lived session is revoked", async () => {
  let revoked = false;
  const srv = createServer((req, res) => {
    if (req.method === "DELETE") {
      assert.equal(req.headers.authorization, "Session viewer-token");
      revoked = true;
      res.writeHead(204);
      res.end();
      return;
    }
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.end('event: error\ndata: {"message":"model unavailable"}\n\n');
  });
  await new Promise((resolve) => srv.listen(0, "127.0.0.1", resolve));
  const base = `http://127.0.0.1:${srv.address().port}`;
  try {
    const result = await readAssistant(`${base}/assistant`, { payload: {} });
    assert.equal(result.ok, false);
    assert.equal(result.error, "model unavailable");
    assert.equal(await revokeAssistantSession(base, "viewer-token"), true);
    assert.equal(revoked, true);
  } finally {
    await new Promise((resolve) => srv.close(resolve));
  }
});

// ------------------------------------------------------- the drain (#1775)

/** A server that sends `first` bytes and then either ends or goes silent with the socket open. */
async function server({ total = null, first = 64 * 1024, silent = false }) {
  const { createServer } = await import("node:http");
  const srv = createServer((_req, res) => {
    res.writeHead(200, total ? { "content-length": String(total) } : {});
    res.write(Buffer.alloc(first, 97));
    if (!silent) res.end(Buffer.alloc((total ?? first) - first, 97));
  });
  await new Promise((r) => srv.listen(0, "127.0.0.1", r));
  const close = () => {
    srv.closeAllConnections();
    srv.close();
  };
  return { url: `http://127.0.0.1:${String(srv.address().port)}/`, close };
}

test("a download that completes is ok, paced or drained", async () => {
  const { readSlowly } = await import("./deploy-probe.mjs");
  const srv = await server({ total: 256 * 1024 });
  try {
    let chunks = 0;
    const s = await readSlowly(srv.url, { streamMs: 1000, stopping: () => true, onChunk: () => (chunks += 1) });
    assert.equal(s.ok, true, String(s.error));
    assert.equal(s.bytes, 256 * 1024);
    assert.ok(chunks > 0);
  } finally {
    srv.close();
  }
});

test("a silent socket fails within the drain timeout once stop arrives, not the 300s one", async () => {
  // deploy 47635924264: the retire killed the old pod with no reset reaching
  // the probe, and the drain sat out the full 300s idle timeout. Here the
  // pacing timeout is 60s and the test fails long before it; only the
  // tightened drain timeout can end the read in time.
  const { readSlowly } = await import("./deploy-probe.mjs");
  const srv = await server({ silent: true });
  try {
    const t0 = Date.now();
    const stopping = () => Date.now() - t0 > 300;
    const s = await Promise.race([
      readSlowly(srv.url, { streamMs: 1000, stopping, idleMs: 60_000, drainIdleMs: 200 }),
      new Promise((_, reject) => setTimeout(() => reject(new Error("still reading after 5s: the drain timeout never applied")), 5000)),
    ]);
    assert.equal(s.ok, false);
    assert.equal(s.bytes, 64 * 1024);
    assert.equal(s.error, "stream idle 0.2s after stop", "the break names the timeout that caught it");
    assert.ok(Date.now() - t0 < 3000, `took ${String(Date.now() - t0)}ms`);
  } finally {
    srv.close();
  }
});

test("a refused connection and a reset mid-response both settle as broken streams", async () => {
  const { readSlowly } = await import("./deploy-probe.mjs");
  const { createServer } = await import("node:http");
  const within = (p) => Promise.race([p, new Promise((_, reject) => setTimeout(() => reject(new Error("never settled")), 5000))]);
  // No response at all: only the request's own `error` can settle this.
  const gone = await new Promise((r) => {
    const s = createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => r(port));
    });
  });
  const refused = await within(readSlowly(`http://127.0.0.1:${String(gone)}/`, { streamMs: 1000, stopping: () => true }));
  assert.equal(refused.ok, false);
  assert.equal(refused.error, "ECONNREFUSED");
  // The pass-1 shape: a declared length, half sent, then the socket reset.
  const srv = createServer((req, res) => {
    res.writeHead(200, { "content-length": String(128 * 1024) });
    res.write(Buffer.alloc(64 * 1024, 97), () => setTimeout(() => req.socket.resetAndDestroy(), 50));
  });
  await new Promise((r) => srv.listen(0, "127.0.0.1", r));
  try {
    const cut = await within(readSlowly(`http://127.0.0.1:${String(srv.address().port)}/`, { streamMs: 1000, stopping: () => true }));
    assert.equal(cut.ok, false);
    assert.ok(cut.bytes > 0 && cut.bytes < 128 * 1024, String(cut.bytes));
    assert.ok(cut.error, "the break is recorded");
  } finally {
    srv.close();
  }
});
