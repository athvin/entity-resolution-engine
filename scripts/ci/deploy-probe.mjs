#!/usr/bin/env node
/**
 * The deploy probe (#1577): measure what a customer sees while a blue/green
 * deploy happens, from INSIDE the cluster, through the same Services the edge
 * routes to.
 *
 * WHY THIS REPLACES THE PORT-FORWARD LOOP. `bluegreen-acceptance.sh` sent its
 * requests through `kubectl port-forward svc/…`. A port-forward resolves the
 * Service to ONE pod when it starts and stays on it, so the loop measured the
 * old colour the whole time and never crossed the flip — its "0 non-2xx" was
 * true and proved nothing about a cutover. Here every request opens a NEW TCP
 * connection to the Service's ClusterIP, so each one is routed afresh and the
 * flip is actually crossed. The verdict also records WHICH builds served the
 * documents (the Next build id embedded in every App Router page) and the
 * deploy phases the CI side marked (`deploy-probe.sh mark`), so "the flip was
 * crossed" is evidence too: neither two builds nor a `flip` mark is reported
 * as inconclusive, never as a pass.
 *
 * TWO MODES, SCOPED CREDENTIALS.
 *   setup  — the init container, the only place the operator token exists.
 *            Ensures the canary org (`deploy-canary`) and its two datasets, seeds
 *            them through the tenant-public API (the pg_launch_proof.rs
 *            recipe), creates a fresh export, and writes the configured admin
 *            or viewer probe key to $WORK_DIR/probe.json. A viewer key never
 *            shares setup's admin seed credential. The optional assistant check
 *            adds an absolute-expiry viewer cookie for the canary org only.
 *   run    — the probe container, holding only those canary credentials. Loops until
 *            $WORK_DIR/stop exists, then drains and prints one
 *            `PROBE_VERDICT {json}` line (also written to verdict.json).
 *            Admin keys revoke themselves; the runner revokes viewer keys.
 *
 * WHAT `run` CHECKS (every request a fresh connection through WEB_URL/API_URL):
 *   doc        a page (`/login`, `/`) — and its build id
 *   asset      every `/_next/static` asset that page references
 *   held       the FIRST round's assets, re-fetched all window long: a browser
 *              holding a page from the old colour still needs its chunks
 *   healthz    `/api/healthz` (web → er-server)
 *   v1         `/v1/…/datasets/default` with the canary key (web → er-server → Postgres)
 *   customer-api  the same dataset through the live Rust customer Service after cutover
 *   v1-lake    `/v1/…/stream/golden-records` (… → the tenant's lake; not the
 *              dataset the runs write, see #1742)
 *   stream     one export download, read SLOWLY so it is still open at the
 *              flip and the retire; the `stream` dataset makes the file larger
 *              than both sockets' buffers, so the handler is genuinely mid-response
 *   run        small runs on `default`, back to back, so one is in flight at
 *              every dispatcher restart; each must end `succeeded`
 *   assistant  one real SSE response armed immediately before each flip; the
 *              cutover waits for it to open and the verdict requires it to finish
 *
 * Env (both modes): WEB_URL, API_URL, CANARY_ORG, WORK_DIR, FIXTURE_DIR.
 *   setup: OPERATOR_TOKEN, BULK_ROWS, CANARY_MODE ("byo"|"auto"), CANARY_BYO_ROOT
 *   run:   MAX_SECONDS, ROUND_MS, DOC_PATHS, STREAM_SECONDS, DRAIN_IDLE_SECONDS,
 *          RUNS ("on"|"off"), ASSISTANT_STREAM ("on"|"off"), EXPECT_FLIPBACK ("1"|"0"),
 *          INTERNAL_API_URL (private session cleanup when API_URL is public)
 * Exit (run): 0 pass · 1 failures · 3 inconclusive (no flip observed).
 */
import http from "node:http";
import https from "node:https";
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export function requestTransport(url) {
  const protocol = new URL(url).protocol;
  if (protocol === "https:") return https;
  if (protocol === "http:") return http;
  throw new Error(`unsupported protocol ${protocol}`);
}

// ---------------------------------------------------------------- pure parts
// Exported for deploy-probe.test.mjs. Nothing below this line until `main`
// touches the network or the filesystem.

/** Every `/_next/static/…` URL a page references, sorted and de-duplicated. */
export function extractAssets(html) {
  const found = new Set();
  for (const m of html.matchAll(/(?:src|href)=["'](\/_next\/static\/[^"'\s?#]+)/g)) {
    found.add(m[1]);
  }
  return [...found].sort();
}

/**
 * The Next build id an App Router page carries in its flight data, as
 * `"b":"<id>"` — escaped inside the `self.__next_f.push` string, which is how
 * it actually appears, or raw. Equal to `.next/BUILD_ID` in the image.
 */
export function extractBuildId(html) {
  const m = html.match(/\\"b\\":\\"([^"\\]+)\\"/) ?? html.match(/"b":"([^"]+)"/);
  return m ? m[1] : null;
}

/** Drop one column from a CSV (the fixtures' `persona_id` is test truth, and
 *  the API refuses an undeclared column). Fixture CSVs are unquoted. */
export function dropColumn(csv, name) {
  const lines = csv.trimEnd().split("\n");
  const idx = lines[0].split(",").indexOf(name);
  if (idx < 0) return `${lines.join("\n")}\n`;
  return `${lines.map((l) => l.split(",").filter((_, i) => i !== idx).join(",")).join("\n")}\n`;
}

/** A deterministic PRNG, so the bulk corpus is the same file every time. */
function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const FIRST = ["James", "Mary", "Robert", "Patricia", "John", "Jennifer", "Michael", "Linda", "David", "Elizabeth", "William", "Barbara", "Richard", "Susan", "Joseph", "Jessica", "Thomas", "Sarah", "Chris", "Karen"];
const LAST = ["Smith", "Johnson", "Williams", "Brown", "Jones", "Garcia", "Miller", "Davis", "Rodriguez", "Martinez", "Hernandez", "Lopez", "Gonzalez", "Wilson", "Anderson", "Thomas", "Taylor", "Moore", "Jackson", "Martin"];
const STREETS = ["Oak St", "Maple Ave", "Pine Rd", "Cedar Ln", "Elm St", "Birch Way", "Lake Dr", "Hill Rd"];
const CITIES = [["Austin", "TX", "787"], ["Denver", "CO", "802"], ["Portland", "OR", "972"], ["Columbus", "OH", "432"], ["Raleigh", "NC", "276"]];

/**
 * `rows` synthetic CRM records in the base_10 `crm` source's columns. About a
 * fifth are near-duplicates of the row before (a nickname-free re-entry with a
 * different id and timestamp), so resolution has real work and the golden
 * export is close to `rows` long.
 */
export function synthCrmCsv(rows, seed = 1577) {
  const rnd = mulberry32(seed);
  const pick = (xs) => xs[Math.floor(rnd() * xs.length)];
  const out = ["crm_id,first_name,last_name,email_address,phone,street_address,city,state,zip,dob,last_modified"];
  let prev = null;
  for (let i = 0; i < rows; i += 1) {
    let r;
    if (prev && rnd() < 0.2) {
      r = { ...prev, phone: prev.phone.replace(/^\((\d{3})\) /, "$1-") };
    } else {
      const [city, state, zip3] = pick(CITIES);
      const first = pick(FIRST);
      const last = pick(LAST);
      const n = Math.floor(rnd() * 1e6);
      r = {
        first,
        last,
        email: `${first}.${last}.${String(n)}@example.com`.toLowerCase(),
        phone: `(${String(200 + Math.floor(rnd() * 700))}) 555-${String(1000 + Math.floor(rnd() * 9000))}`,
        street: `${String(1 + Math.floor(rnd() * 9999))} ${pick(STREETS)}`,
        city,
        state,
        zip: `${zip3}${String(10 + Math.floor(rnd() * 89))}`,
        dob: `19${String(50 + Math.floor(rnd() * 50))}-${String(1 + Math.floor(rnd() * 12)).padStart(2, "0")}-${String(1 + Math.floor(rnd() * 28)).padStart(2, "0")}`,
      };
    }
    prev = r;
    out.push([`S${String(i).padStart(7, "0")}`, r.first, r.last, r.email, r.phone, r.street, r.city, r.state, r.zip, r.dob, "2024-06-01 00:00:00"].join(","));
  }
  return `${out.join("\n")}\n`;
}

/**
 * Phase marks, as `deploy-probe.sh mark <name>` appends them to
 * $WORK_DIR/marks: one `<ISO time> <name>` per line. Malformed lines are
 * dropped rather than trusted.
 */
export function parseMarks(text) {
  return text
    .split("\n")
    .map((l) => l.trim().match(/^(\d{4}-\d\d-\d\dT[\d:.]+Z) ([a-z0-9-]+)$/))
    .filter(Boolean)
    .map((m) => ({ t: m[1], name: m[2] }));
}

/** The deploy phase a moment falls in: the last mark at or before it. */
export function phaseAt(marks, t) {
  let phase = "before-deploy";
  for (const m of marks) if (Date.parse(m.t) <= Date.parse(t)) phase = m.name;
  return phase;
}

/** Whether a stream or run was open while two different builds served pages. */
function sawTwoBuilds(builds) {
  return new Set((builds ?? []).filter(Boolean)).size >= 2;
}

/** Whether [from, to) contains the flip — `to` null means still open. */
function spans(flip, from, to) {
  if (!flip || !from) return false;
  const f = Date.parse(flip.t);
  return Date.parse(from) < f && (to === null || to === undefined || Date.parse(to) > f);
}

/**
 * The verdict. `tally` is {check: {ok, fail}}; `failures` the recorded ones;
 * `builds` [{id, first, last, documents}]; `streams` and `runs` their records;
 * `marks` the deploy phases the CI side announced.
 *
 * Pass needs zero failures AND evidence the flip was crossed: two builds
 * serving documents, or a `flip` mark inside the window. The mark is enough
 * because every request is a fresh connection, routed by the Service's
 * selector at the moment it opens; two builds are the stronger proof, and the
 * only one available when nobody marks the flip.
 */
export function summarize({ tally, failures, builds, streams, runs, assistantStreams = [], marks = [], start, end, expectFlipBack = false }) {
  const failed = Object.values(tally).reduce((n, c) => n + c.fail, 0);
  const streamBad = streams.filter((s) => !s.ok);
  const runBad = runs.filter((r) => r.state !== "succeeded");
  const assistantBad = assistantStreams.filter((s) => !s.ok);
  const flip = marks.find((m) => m.name === "flip") ?? null;
  const flipBack = marks.find((m) => m.name === "flip-back") ?? null;
  const restored = marks.find((m) => m.name === "flip-restored") ?? null;
  const crossed = builds.length >= 2 || flip !== null;
  const clean = failed === 0 && streamBad.length === 0 && runBad.length === 0 && assistantBad.length === 0;
  const streamSpannedFlipBack = streams.some((s) => spans(flipBack, s.start, s.end));
  const runSpannedFlipBack = runs.some((r) => spans(flipBack, r.submitted, r.finished));
  const assistantSpannedFlipBack = assistantStreams.some((s) => spans(flipBack, s.start, s.end));
  const flipBackChecks = {
    flipBackMark: flipBack !== null,
    candidateRestoredMark: restored !== null,
    exportCrossedFlipBack: streamSpannedFlipBack,
    runCrossedFlipBack: runSpannedFlipBack,
    assistantCrossedFlipBack: assistantSpannedFlipBack,
  };
  const flipBackVerified = Object.values(flipBackChecks).every(Boolean);
  let outcome;
  let reason;
  if (!clean) {
    outcome = "fail";
    reason = [
      failed ? `${String(failed)} failed request(s)` : null,
      streamBad.length ? `${String(streamBad.length)} broken stream(s)` : null,
      runBad.length ? `${String(runBad.length)} run(s) not succeeded` : null,
      assistantBad.length ? `${String(assistantBad.length)} broken assistant stream(s)` : null,
    ]
      .filter(Boolean)
      .join(", ");
  } else if (!crossed) {
    outcome = "inconclusive";
    reason = `only ${String(builds.length)} build(s) served documents and no flip was marked — the cutover was not observed`;
  } else if (expectFlipBack && !flipBackVerified) {
    outcome = "inconclusive";
    reason = `flip-back proof incomplete: ${Object.entries(flipBackChecks).filter(([, ok]) => !ok).map(([name]) => name).join(", ")}`;
  } else {
    outcome = "pass";
    reason = `${flip ? "flip marked" : "no flip mark"}, ${String(builds.length)} build(s) observed, no failures${expectFlipBack ? "; export, run and assistant crossed flip-back and the candidate was restored" : ""}`;
  }
  // Every failure, grouped by what failed and in which phase. The raw list
  // below is capped at 50; a held asset re-fetched every 10s passes that in
  // a few minutes, and the known-gap judgement (`judge`) has to see ALL of
  // them — a capped list would let an unexcused failure hide past the cap.
  const groups = new Map();
  for (const f of failures) {
    const phase = f.t ? phaseAt(marks, f.t) : null;
    const key = JSON.stringify([f.check, f.status, f.error ?? null, phase]);
    const g = groups.get(key) ?? { check: f.check, status: f.status, error: f.error ?? null, phase, count: 0, first: f.t, last: f.t, targets: [] };
    g.count += 1;
    g.last = f.t;
    if (g.targets.length < 5 && !g.targets.includes(f.target)) g.targets.push(f.target);
    groups.set(key, g);
  }
  // A stream's or run's phase is where it ENDED — where a break was seen.
  const at = (t) => phaseAt(marks, t ?? end);
  return {
    outcome,
    reason,
    crossed,
    window: { start, end, seconds: Math.round((Date.parse(end) - Date.parse(start)) / 1000) },
    marks,
    builds,
    // Whether the long-lived checks were actually open across the flip — a
    // stream or run that never spanned it proves nothing about it.
    // A null build is "no page read yet", not a build: counting it made a
    // stream opened before the first round "span a build change" (pass-1).
    streamSpannedFlip: streams.some((s) => sawTwoBuilds(s.builds) || spans(flip, s.start, s.end)),
    runSpannedFlip: runs.some((r) => sawTwoBuilds(r.builds) || spans(flip, r.submitted, r.finished)),
    assistantSpannedFlip: assistantStreams.some((s) => sawTwoBuilds(s.builds) || spans(flip, s.start, s.end)),
    flipBackVerified: expectFlipBack ? flipBackVerified : null,
    flipBackChecks: expectFlipBack ? flipBackChecks : null,
    tally,
    failures: failures.slice(0, 50).map((f) => ({ ...f, phase: f.t ? phaseAt(marks, f.t) : null })),
    failuresTruncated: Math.max(0, failures.length - 50),
    failureGroups: [...groups.values()],
    streams: streams.map((s) => ({ ...s, phase: at(s.end) })),
    runs: runs.map((r) => ({ ...r, phase: at(r.finished) })),
    assistantStreams: assistantStreams.map((s) => ({ ...s, phase: at(s.end) })),
  };
}

/**
 * The deploy phases in the order deploy.yml marks them. `judge` reads "at or
 * after" against this order; a mark not in it (a `flip-back` from a failed
 * cutover, a manual name) is never at-or-after anything, so no known gap
 * excuses a failure there.
 */
export const PHASES = ["before-deploy", "deploy-inactive", "smoke", "cutover", "flip", "retire"];
const atOrAfter = (phase, name) => PHASES.includes(phase) && PHASES.indexOf(phase) >= PHASES.indexOf(name);

/**
 * KNOWN GAPS: failures every dev deploy is EXPECTED to show until a filed
 * ticket fixes them (#1578). Without this list every deploy would be red
 * until those fixes land, and a deploy that is always red teaches every
 * reader to ignore it. deploy.yml's own header makes that argument about
 * noise reds. Unexcused failures still turn the deploy red.
 *
 * An entry excuses a failure ONLY WHILE ITS TICKET IS OPEN. deploy-probe.sh
 * looks each ticket up and passes in the open ones. When the fix merges and
 * closes its ticket, the entry stops excusing on that merge's own deploy, so
 * a fix that did not work turns the deploy red instead of hiding behind its
 * own exemption. Delete the entry in the fix's PR.
 *
 * Each matcher sees one failure group, broken stream or failed run, with the
 * phase it was seen in. Keep it as narrow as the measured symptom: a matcher
 * that excuses more than it should hides a new failure.
 */
export const KNOWN_GAPS = [
  {
    ticket: 1586,
    gap: "S4 static-asset skew",
    why: "A page loaded from the old build asks for chunks only the old pods have; after the flip they 404 (seed-5, #1600)",
    group: (g) => (g.check === "asset" || g.check === "held") && g.status === 404 && !g.error && atOrAfter(g.phase, "cutover"),
  },
  {
    ticket: 1585,
    gap: "S3 retire without drain",
    // A paused socket does not read the reset until it reads again, so the
    // break surfaces at or after the retire, never before it (pass-1, #1600).
    why: "The old colour is scaled to 0 within a second of the cutover, cutting a download it is still serving (pass-1, #1600)",
    stream: (s) => !s.ok && atOrAfter(s.phase, "retire"),
  },
];

/**
 * Judge a verdict against KNOWN_GAPS, given which of their tickets are open.
 * Returns a new verdict: each failure group, stream and run gets `knownGap`
 * (the ticket that matches it, or null) and `excused`. The new outcome is
 * `known-gaps` when every failure is excused and the flip was crossed.
 * Otherwise `summarize`'s outcome stands, with a reason naming only what no
 * open ticket covers. A verdict without `failureGroups` excuses nothing
 * (fail closed).
 */
export function judge(verdict, openTickets = []) {
  const open = new Set(openTickets.map(Number));
  const known = new Map();
  const classify = (kind, item, weight) => {
    const gap = KNOWN_GAPS.find((k) => k[kind]?.(item));
    if (!gap) return { ...item, knownGap: null, excused: false };
    const e = known.get(gap.ticket) ?? { ticket: gap.ticket, gap: gap.gap, why: gap.why, open: open.has(gap.ticket), failures: 0, streams: 0, runs: 0 };
    e[kind === "group" ? "failures" : `${kind}s`] += weight;
    known.set(gap.ticket, e);
    return { ...item, knownGap: gap.ticket, excused: e.open };
  };
  const totalFailed = Object.values(verdict.tally ?? {}).reduce((n, c) => n + c.fail, 0);
  const groups = (verdict.failureGroups ?? []).map((g) => classify("group", g, g.count));
  const grouped = groups.reduce((n, g) => n + g.count, 0);
  const streams = (verdict.streams ?? []).map((s) => (s.ok ? { ...s, knownGap: null, excused: false } : classify("stream", s, 1)));
  const assistantStreams = (verdict.assistantStreams ?? []).map((s) => ({ ...s, knownGap: null, excused: false }));
  const runs = (verdict.runs ?? []).map((r) => (r.state === "succeeded" ? { ...r, knownGap: null, excused: false } : classify("run", r, 1)));

  // Failures no group accounts for (a verdict from before the groups existed)
  // are never excused.
  const loose = Math.max(0, totalFailed - grouped);
  const failedLeft = groups.filter((g) => !g.excused).reduce((n, g) => n + g.count, 0) + loose;
  const streamsLeft = streams.filter((s) => !s.ok && !s.excused).length;
  const assistantLeft = assistantStreams.filter((s) => !s.ok).length;
  const runsLeft = runs.filter((r) => r.state !== "succeeded" && !r.excused).length;
  const excusedBy = [...known.values()].filter((k) => k.open).map((k) => `#${String(k.ticket)}`);
  const crossed = verdict.crossed ?? (verdict.builds?.length >= 2 || (verdict.marks ?? []).some((m) => m.name === "flip"));

  let { outcome, reason } = verdict;
  if (outcome === "fail") {
    if (failedLeft + streamsLeft + assistantLeft + runsLeft === 0) {
      outcome = crossed ? "known-gaps" : "inconclusive";
      reason = crossed
        ? `every failure is a known gap with an open ticket (${excusedBy.join(", ")})`
        : `every failure is a known gap (${excusedBy.join(", ")}), but the cutover was not observed`;
    } else {
      reason = [
        failedLeft ? `${String(failedLeft)} failed request(s)` : null,
        streamsLeft ? `${String(streamsLeft)} broken stream(s)` : null,
        assistantLeft ? `${String(assistantLeft)} broken assistant stream(s)` : null,
        runsLeft ? `${String(runsLeft)} run(s) not succeeded` : null,
      ]
        .filter(Boolean)
        .join(", ");
      reason += excusedBy.length ? ` that no open known-gap ticket covers (more excused by ${excusedBy.join(", ")})` : " that no open known-gap ticket covers";
    }
  }
  if (verdict.keyRevoked === false || verdict.assistantSessionRevoked === false) {
    outcome = "fail";
    reason = verdict.keyRevoked === false ? "the probe key was not revoked" : "the assistant session was not revoked";
  }
  return { ...verdict, outcome, reason, failureGroups: groups, streams, assistantStreams, runs, knownGaps: [...known.values()] };
}

/** The exit code for a verdict, shared with deploy-probe.sh's reading of it. */
export function exitCodeFor(verdict) {
  if (verdict.keyRevoked === false || verdict.assistantSessionRevoked === false) return 1;
  return { pass: 0, "known-gaps": 0, fail: 1, inconclusive: 3 }[verdict.outcome] ?? 2;
}

/** The verdict as Markdown, for a terminal and for $GITHUB_STEP_SUMMARY. */
export function renderReport(v) {
  const icon = { pass: "✅", "known-gaps": "⚠️", fail: "❌", inconclusive: "❔" }[v.outcome] ?? "❓";
  const tag = (x) => (x.knownGap ? ` — known gap #${String(x.knownGap)}${x.excused ? "" : ", NOT excused (ticket closed)"}` : "");
  const lines = [
    `### ${icon} Deploy probe: ${v.outcome}`,
    "",
    `${v.reason}. Window ${String(v.window.seconds)}s (${v.window.start} → ${v.window.end}).`,
    "",
    "| check | ok | failed |",
    "|---|---:|---:|",
    ...Object.entries(v.tally).map(([k, c]) => `| ${k} | ${String(c.ok)} | ${String(c.fail)} |`),
    "",
    `**Phases:** ${["before-deploy", ...(v.marks ?? []).map((m) => `${m.name} ${m.t.slice(11, 19)}`)].join(" → ")}`,
    "",
    `**Builds that served documents:** ${v.builds.map((b) => `\`${b.id}\` (${String(b.documents)} docs, ${b.first} → ${String(b.last)})`).join(", ") || "none"}`,
    "",
    `**Streams:** ${String(v.streams.length)} — ${v.streams.filter((s) => s.ok).length} complete; one spanned the flip: ${v.streamSpannedFlip ? "yes" : "no"}`,
    `**Runs:** ${String(v.runs.length)} — ${String(v.runs.filter((r) => r.state === "succeeded").length)} succeeded; one spanned the flip: ${v.runSpannedFlip ? "yes" : "no"}`,
    `**Assistant streams:** ${String(v.assistantStreams?.length ?? 0)} — ${String((v.assistantStreams ?? []).filter((s) => s.ok).length)} complete; one spanned the flip: ${v.assistantSpannedFlip ? "yes" : "no"}`,
  ];
  if (v.flipBackChecks) {
    lines.push(`**Flip-back proof:** ${v.flipBackVerified ? "passed" : "incomplete"} — ${Object.entries(v.flipBackChecks).map(([name, ok]) => `${name}=${ok ? "yes" : "no"}`).join(", ")}`);
  }
  if (v.knownGaps?.length) {
    lines.push("", "**Known gaps seen** (scripts/ci/deploy-probe.mjs `KNOWN_GAPS`):");
    for (const k of v.knownGaps) {
      const seen = [k.failures ? `${String(k.failures)} failed request(s)` : null, k.streams ? `${String(k.streams)} broken stream(s)` : null, k.runs ? `${String(k.runs)} failed run(s)` : null].filter(Boolean).join(", ");
      lines.push(`- #${String(k.ticket)} ${k.gap}: ${seen}. ${k.open ? "Excused while the ticket is open." : "**Not excused: the ticket is closed, so its fix did not hold.**"} ${k.why}`);
    }
  }
  const groups = v.failureGroups ?? [];
  if (groups.length) {
    lines.push("", "| check | result | phase | count | first → last | e.g. |", "|---|---|---|---:|---|---|");
    for (const g of groups) lines.push(`| ${g.check} | ${[String(g.status), g.error].filter(Boolean).join(" ")}${tag(g)} | ${String(g.phase)} | ${String(g.count)} | ${String(g.first).slice(11, 19)} → ${String(g.last).slice(11, 19)} | \`${String(g.targets[0] ?? "")}\` |`);
  }
  const badStreams = v.streams.filter((s) => !s.ok);
  const badAssistantStreams = (v.assistantStreams ?? []).filter((s) => !s.ok);
  const badRuns = v.runs.filter((r) => r.state !== "succeeded");
  if (v.failures.length || badStreams.length || badAssistantStreams.length || badRuns.length) {
    lines.push("", "<details><summary>Failures</summary>", "", "```");
    for (const f of v.failures) lines.push(`${f.t ?? ""} [${f.phase ?? "?"}] ${f.check} ${f.target ?? ""} → ${String(f.status)} ${f.error ?? ""} (page build ${String(f.build)})`);
    if (v.failuresTruncated) lines.push(`… and ${String(v.failuresTruncated)} more`);
    for (const s of badStreams) lines.push(`stream ${s.start} → ${String(s.end)} [${String(s.phase ?? "?")}]: ${String(s.bytes)}/${String(s.expected)} bytes, ${String(s.error)}${tag(s)}`);
    for (const s of badAssistantStreams) lines.push(`assistant ${s.start} → ${String(s.end)} [${String(s.phase ?? "?")}]: ${String(s.events)} events, ${String(s.error)}`);
    for (const r of badRuns) lines.push(`run ${String(r.job)} submitted ${r.submitted} [${String(r.phase ?? "?")}]: ${r.state} ${r.error ?? ""}${tag(r)}`);
    lines.push("```", "", "</details>");
  }
  return `${lines.join("\n")}\n`;
}

// ------------------------------------------------------------------- network

const env = (k, d) => process.env[k] ?? d;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const now = () => new Date().toISOString();

/**
 * One request on a NEW connection (`agent: false` + `Connection: close`): the
 * property the whole probe rests on, because a reused keep-alive socket stays
 * on the pod it first reached exactly as a port-forward does.
 */
function fresh(url, { method = "GET", headers = {}, body, timeoutMs = 10_000 } = {}) {
  return new Promise((resolve) => {
    const t0 = Date.now();
    const req = requestTransport(url).request(url, { method, agent: false, headers: { connection: "close", ...headers } }, (res) => {
      const chunks = [];
      res.on("data", (c) => chunks.push(c));
      res.on("end", () =>
        resolve({ status: res.statusCode ?? 0, headers: res.headers, body: Buffer.concat(chunks), ms: Date.now() - t0, complete: res.complete }),
      );
      res.on("error", (e) => resolve({ status: 0, error: e.code ?? e.message, ms: Date.now() - t0 }));
    });
    req.setTimeout(timeoutMs, () => req.destroy(new Error("timeout")));
    req.on("error", (e) => resolve({ status: 0, error: e.code ?? e.message, ms: Date.now() - t0 }));
    if (body) req.write(body);
    req.end();
  });
}

/** JSON helper for setup and run bookkeeping (not counted as a probe check). */
async function call(base, method, path, token, payload, extra = {}) {
  const headers = { authorization: `Bearer ${token}`, ...extra };
  let body;
  if (payload !== undefined) {
    body = Buffer.from(JSON.stringify(payload));
    headers["content-type"] = "application/json";
    headers["content-length"] = String(body.length);
  }
  const r = await fresh(`${base}${path}`, { method, headers, body, timeoutMs: 60_000 });
  let json = null;
  try {
    json = r.body?.length ? JSON.parse(r.body.toString("utf8")) : null;
  } catch {
    json = null;
  }
  return { status: r.status, json, error: r.error, text: r.body?.toString("utf8").slice(0, 400) };
}

/** Verify that the customer service can read the dataset setup created. */
export async function checkCustomerDataset(base, org, key) {
  const result = await call(base, "GET", `/v1/orgs/${encodeURIComponent(org)}/datasets/default`, key);
  return result.status === 200 && result.json?.name === "default"
    ? { status: 200 }
    : { status: result.status, error: "customer dataset read failed" };
}

export async function revokeAssistantSession(base, token) {
  const response = await fresh(`${base}/internal/web/session`, {
    method: "DELETE",
    headers: { authorization: `Session ${token}` },
  });
  return response.status === 204;
}

export async function revokeStaleKeys(base, org, token) {
  const listed = await call(base, "GET", `/v1/orgs/${encodeURIComponent(org)}/api-keys`, token);
  if (listed.status >= 300) throw new Error(`list stale canary keys: ${String(listed.status)} ${listed.text}`);
  let count = 0;
  for (const key of listed.json?.keys ?? []) {
    if (key.revoked_at) continue;
    const revoked = await call(base, "DELETE", `/v1/orgs/${encodeURIComponent(org)}/api-keys/${key.id}`, token);
    if (revoked.status >= 300) throw new Error(`revoke stale canary key ${key.id}: ${String(revoked.status)} ${revoked.text}`);
    count += 1;
  }
  return count;
}

function multipartCsv(filename, content) {
  const boundary = `zdprobe${String(Date.now())}`;
  const body = Buffer.concat([
    Buffer.from(`--${boundary}\r\nContent-Disposition: form-data; name="file"; filename="${filename}"\r\nContent-Type: text/csv\r\n\r\n`),
    Buffer.from(content),
    Buffer.from(`\r\n--${boundary}--\r\n`),
  ]);
  return { body, type: `multipart/form-data; boundary=${boundary}` };
}

/**
 * One export download, read SLOWLY (paced so the whole body would take about
 * `streamMs`) until `stopping()` turns true, then at full speed. Resolves to
 * {start, end, status, bytes, expected, ok, error} and never rejects;
 * `onChunk` runs on every chunk.
 *
 * TWO IDLE TIMEOUTS. While pacing it is `idleMs` (300s): the probe pauses the
 * socket itself, so a quiet one may only be slow. Once stopping it is
 * `drainIdleMs`: the probe now reads as fast as the server sends, so a socket
 * that stays silent is dead. The retire kills the old pod's connections
 * without a reset reaching the client, and waiting out 300s for one cost
 * every dev deploy five minutes (#1775, deploy 47635924264).
 */
export function readSlowly(url, { headers = {}, streamMs, stopping, onChunk = () => {}, idleMs = 300_000, drainIdleMs = 30_000 }) {
  const s = { start: now(), end: null, status: null, bytes: 0, expected: null, ok: false, error: null };
  return new Promise((resolve) => {
    let tighten = null;
    const done = () => {
      clearInterval(tighten);
      s.end ??= now();
      resolve(s);
    };
    const req = requestTransport(url).request(url, { agent: false, headers: { connection: "close", ...headers } }, (res) => {
      s.status = res.statusCode;
      s.expected = Number(res.headers["content-length"] ?? 0) || null;
      const rate = Math.max(16 * 1024, (s.expected ?? 8 * 1024 * 1024) / (streamMs / 1000));
      res.on("data", (chunk) => {
        s.bytes += chunk.length;
        onChunk();
        if (!stopping()) {
          res.pause();
          setTimeout(() => res.resume(), (chunk.length / rate) * 1000);
        }
      });
      res.on("end", () => {
        s.end = now();
        s.ok = res.statusCode === 200 && res.complete && (s.expected === null || s.bytes === s.expected);
        if (!s.ok) s.error ??= `incomplete: ${String(s.bytes)}/${String(s.expected)} bytes, status ${String(res.statusCode)}`;
        done();
      });
      res.on("aborted", () => {
        s.error ??= "aborted mid-response";
      });
      res.on("error", (e) => {
        s.error ??= e.code ?? e.message;
      });
      // A safety net. `close` always follows, so a response that ends with
      // neither `end` nor the request's `error` still settles. On Node 22
      // every break the tests can make (a reset, a destroy, the drain
      // timeout) also reaches the request's `error`. Without the net, a
      // case that did not would hang the drain until STOP_TIMEOUT.
      res.on("close", () => {
        if (!res.complete) s.error ??= "closed mid-response";
        done();
      });
    });
    // ONE handler, its message chosen when it fires. `req.setTimeout(ms, cb)`
    // ADDS a listener, so a second callback for the drain left the first one
    // in front, and a break the 30s drain timeout caught was recorded as
    // "stream idle 300s" (#1781, deploy 47642200152). Tightening only changes
    // the duration.
    let drained = false;
    req.setTimeout(idleMs, () =>
      req.destroy(new Error(drained ? `stream idle ${String(drainIdleMs / 1000)}s after stop` : `stream idle ${String(idleMs / 1000)}s`)),
    );
    tighten = setInterval(() => {
      if (!stopping()) return;
      clearInterval(tighten);
      drained = true;
      req.setTimeout(drainIdleMs);
    }, 250);
    req.on("error", (e) => {
      s.error ??= e.code ?? e.message;
      done();
    });
    req.end();
  });
}

export function readAssistant(url, { headers = {}, payload, stopping = () => false, onOpen = () => {}, onEvent = () => {}, idleMs = 300_000, drainIdleMs = 30_000 }) {
  const s = { start: now(), end: null, status: null, events: 0, textBytes: 0, done: false, ok: false, error: null };
  return new Promise((resolve) => {
    let opened = false;
    let tighten = null;
    const open = () => {
      if (opened) return;
      opened = true;
      onOpen();
    };
    const done = () => {
      clearInterval(tighten);
      s.end ??= now();
      resolve(s);
    };
    const body = Buffer.from(JSON.stringify(payload));
    const req = requestTransport(url).request(url, {
      method: "POST",
      agent: false,
      headers: { connection: "close", "content-type": "application/json", "content-length": String(body.length), ...headers },
    }, (res) => {
      open();
      s.status = res.statusCode;
      let buffered = "";
      res.on("data", (chunk) => {
        buffered += chunk.toString("utf8");
        for (;;) {
          const end = buffered.indexOf("\n\n");
          if (end < 0) break;
          const frame = buffered.slice(0, end);
          buffered = buffered.slice(end + 2);
          const lines = frame.split("\n");
          const name = lines.find((line) => line.startsWith("event: "))?.slice(7);
          if (!name) continue;
          const raw = lines.filter((line) => line.startsWith("data: ")).map((line) => line.slice(6)).join("\n");
          let data = null;
          try { data = raw ? JSON.parse(raw) : null; } catch { s.error ??= "invalid SSE JSON"; }
          s.events += 1;
          if (name === "text") s.textBytes += Buffer.byteLength(data?.delta ?? "");
          if (name === "done") s.done = true;
          if (name === "error") s.error ??= data?.message ?? "assistant error event";
          onEvent();
        }
      });
      res.on("end", () => {
        s.end = now();
        s.ok = res.statusCode === 200 && res.complete && s.done && !s.error;
        if (!s.ok) s.error ??= `incomplete assistant stream: status ${String(res.statusCode)}, ${String(s.events)} events, done=${s.done}`;
        done();
      });
      res.on("aborted", () => { s.error ??= "aborted mid-response"; });
      res.on("error", (error) => { s.error ??= error.code ?? error.message; });
      res.on("close", () => {
        if (!res.complete) s.error ??= "closed mid-response";
        done();
      });
    });
    let drained = false;
    req.setTimeout(idleMs, () => req.destroy(new Error(drained ? `assistant idle ${String(drainIdleMs / 1000)}s after stop` : `assistant idle ${String(idleMs / 1000)}s`)));
    tighten = setInterval(() => {
      if (!stopping()) return;
      clearInterval(tighten);
      drained = true;
      req.setTimeout(drainIdleMs);
    }, 250);
    req.on("error", (error) => {
      open();
      s.error ??= error.code ?? error.message;
      done();
    });
    req.end(body);
  });
}

const TERMINAL = new Set(["succeeded", "failed", "canceled"]);

async function settle(base, token, org, ds, ids, deadlineMs, label) {
  const out = [];
  for (const id of ids) {
    for (;;) {
      const r = await call(base, "GET", `/v1/orgs/${org}/datasets/${ds}/jobs/${id}`, token);
      // A 404 never turns into a state, so waiting on it only burns the
      // deadline (seed-4 spun for half an hour on one).
      if (r.status === 404) throw new Error(`${label}: job ${id} is not on dataset ${ds}`);
      const state = r.json?.state;
      if (state && TERMINAL.has(state)) {
        out.push({ id, kind: r.json.kind, state, error: r.json.error_detail ?? null });
        break;
      }
      if (Date.now() > deadlineMs) throw new Error(`${label}: job ${id} did not settle (last state ${String(state)})`);
      await sleep(5000);
    }
  }
  const bad = out.filter((j) => j.state !== "succeeded");
  if (bad.length) throw new Error(`${label}: ${JSON.stringify(bad)}`);
  return out;
}

// --------------------------------------------------------------------- setup

const CONFIG_MARKER = "# zd-canary-config v1";
/** The dataset the slow export stream reads. Not `bulk`: that name is held by
 *  the first attempt, purging in dev `ci` until 2026-12-12 and reserved after. */
const STREAM_DS = "stream";

async function setup() {
  const API = env("API_URL", "http://er-api:8000");
  const OP = env("OPERATOR_TOKEN", "");
  const ORG = env("CANARY_ORG", "deploy-canary");
  const FIX = env("FIXTURE_DIR", "/probe");
  const WORK = env("WORK_DIR", "/work");
  const BULK_ROWS = Number(env("BULK_ROWS", "100000"));
  const ROLE = env("PROBE_KEY_ROLE", "admin");
  const ASSISTANT = env("ASSISTANT_STREAM", "off") === "on";
  if (!["admin", "viewer"].includes(ROLE)) throw new Error(`PROBE_KEY_ROLE must be admin or viewer, not ${ROLE}`);
  if (!OP) throw new Error("OPERATOR_TOKEN is not set");
  const deadline = Date.now() + Number(env("SETUP_SECONDS", "3000")) * 1000;
  const log = (m) => console.log(`[setup ${now()}] ${m}`);

  // Two ways an org comes to exist. `auto`: the server provisions it from its
  // deployment profile (ER_PROVISION_MODE). `byo` (dev `ci`, which has no
  // profile): the org row carries its own config file and a file-backed lake
  // on the shared volume, exactly as check_kind.sh and the live orgs there
  // were made. In BYO mode the server creates neither the lake directory nor
  // the config file (`create_local_lake` runs only for auto), so setup — the
  // one container that mounts the volume — makes both first.
  const MODE = env("CANARY_MODE", "byo");
  const ROOT = env("CANARY_BYO_ROOT", "/srv/er");
  const yaml = `${CONFIG_MARKER}\n${readFileSync(join(FIX, "config.yaml"), "utf8")}`;
  // A dataset job reads ONLY its dataset's env (pg.rs `lake_env_for_job`),
  // and the default dataset copies the org's env once, at creation
  // (`ensure.sql` is ON CONFLICT DO NOTHING) — so the env must be complete
  // the first time, model and term frequencies included, or the org can
  // never run (the first canary was made without ER_TF_PATH and had to be
  // purged). The starter model and TF snapshot are the committed fixtures
  // every pg/lake test scores against, the same ones frontend/dev/seed.mjs uses.
  const engine = `${ROOT}/data/${ORG}/engine`;
  const byo = (ds) => {
    const lake = `${ROOT}/data/${ORG}/${ds}`;
    const config = `${ROOT}/configs/${ORG}-${ds}.yaml`;
    // Each dataset needs its OWN drop root: an import is refused outright
    // without one ("has no drop_root"), a dataset does not inherit the org's,
    // and none of it can be patched after creation — `bulk`, the first stream
    // dataset, was made without one and had to be purged. A sibling rather
    // than a child of the org's root, so no dataset's drop holds another's.
    const drop = ds === "default" ? `${ROOT}/drop/${ORG}` : `${ROOT}/drop/${ORG}-${ds}`;
    for (const d of [lake, dirname(config), engine, drop]) mkdirSync(d, { recursive: true });
    for (const f of ["model_test_v1.json", "model_test_v1.tf.csv", "nickname_variants.csv"]) {
      if (!existsSync(join(engine, f))) writeFileSync(join(engine, f), readFileSync(join(FIX, f)));
    }
    if (!existsSync(config)) writeFileSync(config, yaml);
    return {
      config_path: config,
      drop_root: drop,
      env: {
        ER_CONFIG_PATH: config,
        ER_LAKE_CATALOG: `${lake}/catalog.ducklake`,
        ER_LAKE_DATA_PATH: `${lake}/`,
        ER_MODEL_PATH: `${engine}/model_test_v1.json`,
        ER_TF_PATH: `${engine}/model_test_v1.tf.csv`,
        ER_LEXICON_PATH: `${engine}/nickname_variants.csv`,
        ER_MODEL_VERSION: "v0001",
        ER_TF_SNAPSHOT_ID: "01JWMDTFSNAP00000000000001",
      },
    };
  };

  // Every run, not only at creation: the directories are idempotent, and an
  // org made by an earlier run still needs its drop roots to exist.
  const datasets = ["default", STREAM_DS];
  const spec = Object.fromEntries(datasets.map((ds) => [ds, MODE === "byo" ? byo(ds) : {}]));

  const org = await call(API, "GET", `/v1/orgs/${ORG}`, OP);
  if (org.status === 404) {
    const body = { name: ORG, ...spec.default };
    const made = await call(API, "POST", "/v1/orgs", OP, body);
    if (made.status >= 300) throw new Error(`create org (${MODE}): ${String(made.status)} ${made.text}`);
    log(`org ${ORG} created (${MODE})`);
  } else if (org.status !== 200) {
    throw new Error(`read org: ${String(org.status)} ${org.text ?? org.error}`);
  }

  for (const ds of datasets) {
    let d = await call(API, "GET", `/v1/orgs/${ORG}/datasets/${ds}`, OP);
    if (d.status === 404 && ds !== "default") {
      const body = { name: ds, entity_type: "person", ...spec[ds] };
      const made = await call(API, "POST", `/v1/orgs/${ORG}/datasets`, OP, body);
      if (made.status >= 300) throw new Error(`create dataset ${ds}: ${String(made.status)} ${made.text}`);
      log(`dataset ${ds} created`);
    }
    while (d.json?.state !== "active") {
      if (Date.now() > deadline) throw new Error(`dataset ${ds} never became active (${String(d.json?.state)})`);
      await sleep(3000);
      d = await call(API, "GET", `/v1/orgs/${ORG}/datasets/${ds}`, OP);
    }
  }

  const staleKeys = await revokeStaleKeys(API, ORG, OP);
  if (staleKeys) log(`revoked ${String(staleKeys)} stale canary key(s)`);

  const minted = await call(API, "POST", `/v1/orgs/${ORG}/api-keys`, OP, { role: "admin" });
  if (minted.status >= 300 || !minted.json?.key) throw new Error(`mint key: ${String(minted.status)} ${minted.text}`);
  const KEY = minted.json.key;
  const keyId = String(minted.json.id);
  log(`minted probe key ${keyId}`);

  // From here a failure must take every minted key with it: the probe container
  // never starts when setup exits non-zero. Production gets a viewer key after
  // seeding, and its admin seed key is revoked before the probe starts.
  let probeKey = KEY;
  let probeKeyId = keyId;
  let sessionToken = null;
  try {
    const { exportId, exportRows } = await seedCanary({ API, ORG, FIX, KEY, BULK_ROWS, datasets, yaml, deadline, log });
    if (ROLE === "viewer") {
      const mintedProbe = await call(API, "POST", `/v1/orgs/${ORG}/api-keys`, OP, { role: ROLE });
      if (mintedProbe.status >= 300 || !mintedProbe.json?.key) throw new Error(`mint viewer key: ${String(mintedProbe.status)} ${mintedProbe.text}`);
      probeKey = mintedProbe.json.key;
      probeKeyId = String(mintedProbe.json.id);
      const revoked = await call(API, "DELETE", `/v1/orgs/${ORG}/api-keys/${keyId}`, OP);
      if (revoked.status >= 300) throw new Error(`revoke admin seed key: ${String(revoked.status)} ${revoked.text}`);
      log(`admin seed key revoked; minted viewer probe key ${probeKeyId}`);
    }
    if (ASSISTANT) {
      const issued = await call(API, "POST", "/internal/web/deploy-probe/session", OP);
      if (issued.status !== 201 || !issued.json?.session_token) throw new Error(`assistant session: ${String(issued.status)} ${issued.text}`);
      sessionToken = issued.json.session_token;
      log("short-lived viewer session issued for the assistant stream");
    }
    writeFileSync(join(WORK, "probe.json"), JSON.stringify({ org: ORG, key: probeKey, keyId: probeKeyId, keyRole: ROLE, exportId, exportRows, sessionToken }));
  } catch (e) {
    if (sessionToken) await revokeAssistantSession(API, sessionToken);
    const r = await call(API, "DELETE", `/v1/orgs/${ORG}/api-keys/${keyId}`, OP);
    log(`setup failed; revoking seed key ${keyId}: ${String(r.status)}`);
    if (probeKeyId !== keyId) {
      const revoked = await call(API, "DELETE", `/v1/orgs/${ORG}/api-keys/${probeKeyId}`, OP);
      log(`setup failed; revoking viewer key ${probeKeyId}: ${String(revoked.status)}`);
    }
    throw e;
  }
  log("ready");
}

/** Publish the marker config, seed both datasets once, and make a fresh export. */
async function seedCanary({ API, ORG, FIX, KEY, BULK_ROWS, datasets, yaml, deadline, log }) {
  for (const ds of datasets) {
    const active = await call(API, "GET", `/v1/orgs/${ORG}/datasets/${ds}/config`, KEY);
    if (active.json?.yaml?.startsWith(CONFIG_MARKER)) continue;
    const v = await call(API, "POST", `/v1/orgs/${ORG}/datasets/${ds}/config/versions`, KEY, { yaml });
    if (v.status >= 300) throw new Error(`config version on ${ds}: ${String(v.status)} ${v.text}`);
    const p = await call(API, "POST", `/v1/orgs/${ORG}/datasets/${ds}/config/versions/${String(v.json.version)}/publish`, KEY, {});
    if (p.status >= 300) throw new Error(`publish on ${ds}: ${String(p.status)} ${p.text}`);
    // A guard, not a workaround any more: until #1668 fixed #1649 the publish
    // idempotency keys were org-scoped, so the FIRST publish on an org's
    // second dataset answered with the first dataset's jobs and enqueued
    // nothing — a seed that waited on them settled on another dataset's work.
    // Keep only the jobs that really are this dataset's; if any were not,
    // submit the train the publish should have, and let the seed import's own
    // run do the rebuild (the dataset is empty until then).
    const ids = [];
    let foreign = 0;
    for (const id of p.json.jobs_enqueued ?? []) {
      const j = await call(API, "GET", `/v1/orgs/${ORG}/datasets/${ds}/jobs/${id}`, KEY);
      if (j.status === 404) foreign += 1;
      else ids.push(id);
    }
    if (foreign > 0) {
      log(`publish on ${ds} answered with ${String(foreign)} job(s) of another dataset (#1649); submitting train directly`);
      const t = await call(API, "POST", `/v1/orgs/${ORG}/datasets/${ds}/jobs`, KEY, { kind: "train" });
      if (t.status >= 300 || !t.json?.id) throw new Error(`train on ${ds}: ${String(t.status)} ${t.text}`);
      ids.push(t.json.id);
    }
    await settle(API, KEY, ORG, ds, ids, deadline, `publish ${ds}`);
    log(`config published on ${ds}`);
  }

  // Imports take a multipart body, so they go through `fresh` directly.
  const importCsv = async (ds, source, csv, name) => {
    const { body, type } = multipartCsv(name, csv);
    const r = await fresh(`${API}/v1/orgs/${ORG}/datasets/${ds}/imports?source=${source}`, {
      method: "POST",
      headers: { authorization: `Bearer ${KEY}`, "content-type": type, "content-length": String(body.length) },
      body,
      timeoutMs: 300_000,
    });
    let json = null;
    try {
      json = r.body?.length ? JSON.parse(r.body.toString("utf8")) : null;
    } catch {
      json = null;
    }
    if (r.status !== 202 || !json?.job?.id) throw new Error(`import ${ds}/${source}: ${String(r.status)} ${r.body?.toString("utf8").slice(0, 300) ?? r.error}`);
    return json.job.id;
  };
  // "Seeded" = has a delivery. Not golden-records: that list answers in Arrow,
  // not JSON. A seed that failed made `settle` throw, so a delivery that exists
  // is one that succeeded.
  const seeded = async (ds) => {
    const g = await call(API, "GET", `/v1/orgs/${ORG}/datasets/${ds}/imports?limit=1`, KEY);
    if (g.status !== 200) throw new Error(`list imports on ${ds}: ${String(g.status)} ${g.text}`);
    return Array.isArray(g.json?.items) && g.json.items.length > 0;
  };

  if (!(await seeded("default"))) {
    const ids = [];
    for (const source of ["crm", "billing", "webforms"]) {
      const csv = dropColumn(readFileSync(join(FIX, `${source}.csv`), "utf8"), "persona_id");
      ids.push(await importCsv("default", source, csv, `${source}.csv`));
    }
    await settle(API, KEY, ORG, "default", ids, deadline, "seed default");
    log("default seeded with base_10");
  }
  if (BULK_ROWS > 0 && !(await seeded(STREAM_DS))) {
    const id = await importCsv(STREAM_DS, "crm", synthCrmCsv(BULK_ROWS), `zd-synthetic-${String(BULK_ROWS)}.csv`);
    await settle(API, KEY, ORG, STREAM_DS, [id], deadline, `seed ${STREAM_DS}`);
    log(`${STREAM_DS} seeded with ${String(BULK_ROWS)} synthetic rows`);
  }

  let exportId = null;
  let exportRows = null;
  if (BULK_ROWS > 0) {
    const e = await call(API, "POST", `/v1/orgs/${ORG}/datasets/${STREAM_DS}/exports`, KEY, { kind: "golden", format: "csv" });
    if (e.status >= 300 || !e.json?.export_id) throw new Error(`export: ${String(e.status)} ${e.text}`);
    exportId = e.json.export_id;
    for (;;) {
      const s = await call(API, "GET", `/v1/orgs/${ORG}/datasets/${STREAM_DS}/exports/${exportId}`, KEY);
      if (s.json?.state === "succeeded") {
        exportRows = s.json.rows ?? null;
        break;
      }
      if (s.json?.state && TERMINAL.has(s.json.state)) throw new Error(`export ${exportId} ${s.json.state}: ${String(s.json.error_class)}`);
      if (Date.now() > deadline) throw new Error(`export ${exportId} did not finish`);
      await sleep(3000);
    }
    log(`export ${exportId} ready (${String(exportRows)} rows)`);
  }
  return { exportId, exportRows };
}

// ----------------------------------------------------------------------- run

async function run() {
  const WEB = env("WEB_URL", "http://er-web:3000");
  const API = env("API_URL", "http://er-api:8000");
  const CONTROL_API = env("INTERNAL_API_URL", "http://er-api:8000");
  const WORK = env("WORK_DIR", "/work");
  const STOP = join(WORK, "stop");
  const MAX_MS = Number(env("MAX_SECONDS", "5400")) * 1000;
  const ROUND_MS = Number(env("ROUND_MS", "1000"));
  const DOCS = env("DOC_PATHS", "/login,/").split(",").filter(Boolean);
  const STREAM_MS = Number(env("STREAM_SECONDS", "1200")) * 1000;
  const DRAIN_IDLE_MS = Number(env("DRAIN_IDLE_SECONDS", "30")) * 1000;
  const RUNS = env("RUNS", "on") === "on";
  const ASSISTANT = env("ASSISTANT_STREAM", "off") === "on";
  const EXPECT_FLIPBACK = env("EXPECT_FLIPBACK", "0") === "1";
  const { org: ORG, key: KEY, keyId, keyRole = "admin", exportId, sessionToken } = JSON.parse(readFileSync(join(WORK, "probe.json"), "utf8"));
  const auth = { authorization: `Bearer ${KEY}` };
  const start = now();
  const t0 = Date.now();
  const stopping = () => existsSync(STOP) || Date.now() - t0 > MAX_MS;

  const tally = {};
  const failures = [];
  const buildMap = new Map();
  let currentBuild = null;
  const record = (check, target, r, build = currentBuild) => {
    const ok = r.status >= 200 && r.status < 400 && !r.error;
    tally[check] ??= { ok: 0, fail: 0 };
    tally[check][ok ? "ok" : "fail"] += 1;
    if (!ok) failures.push({ t: now(), check, target, status: r.status, error: r.error ?? null, build });
    return ok;
  };

  // --- the slow stream: one export download at a time, read at a rate that
  // spreads it over STREAM_SECONDS, drained at full speed once stop arrives.
  const streams = [];
  const streamTask = (async () => {
    if (!exportId) return;
    const url = `${API}/v1/orgs/${ORG}/datasets/${STREAM_DS}/exports/${exportId}/download`;
    while (!stopping()) {
      const builds = currentBuild ? [currentBuild] : [];
      const onChunk = () => {
        if (currentBuild && !builds.includes(currentBuild)) builds.push(currentBuild);
      };
      const s = await readSlowly(url, { headers: auth, streamMs: STREAM_MS, stopping, onChunk, drainIdleMs: DRAIN_IDLE_MS });
      streams.push({ ...s, builds });
      if (!s.ok) await sleep(2000);
    }
  })();

  // --- back-to-back small runs on `default`.
  const runs = [];
  const runTask = (async () => {
    if (!RUNS) return;
    let n = 0;
    while (!stopping()) {
      n += 1;
      const stamp = new Date().toISOString().replace("T", " ").slice(0, 19);
      const record1 = { crm_id: "C001", first_name: "Robert", last_name: "Chen", email_address: "robert.chen@example.com", phone: `(628) 555-${String(1000 + (n % 9000))}`, street_address: "1420 Judah Street Apt 5", city: "San Francisco", state: "CA", zip: "94107", dob: "1985-03-14", last_modified: stamp };
      const r = await call(API, "POST", `/v1/orgs/${ORG}/datasets/default/records/ingest`, KEY, { source: "crm", records: [record1] }, { "idempotency-key": `zd-probe-${start}-${String(n)}` });
      if (r.status !== 202 || !r.json?.job?.id) {
        runs.push({ job: null, submitted: now(), state: `submit ${String(r.status)}`, error: r.text ?? r.error });
        await sleep(10_000);
        continue;
      }
      const rec = { job: r.json.job.id, submitted: now(), state: "queued", error: null, finished: null, builds: currentBuild ? [currentBuild] : [] };
      runs.push(rec);
      const deadline = Date.now() + 1_800_000;
      for (;;) {
        await sleep(5000);
        const j = await call(API, "GET", `/v1/orgs/${ORG}/datasets/default/jobs/${rec.job}`, KEY);
        if (j.json?.state) rec.state = j.json.state;
        if (currentBuild && !rec.builds.includes(currentBuild)) rec.builds.push(currentBuild);
        if (TERMINAL.has(rec.state)) {
          rec.finished = now();
          rec.error = j.json.error_detail ?? j.json.error_class ?? null;
          break;
        }
        if (Date.now() > deadline) {
          rec.state = `timeout(${rec.state})`;
          break;
        }
      }
    }
  })();

  // Each cutover arms one assistant request and waits for its response to open.
  const assistantStreams = [];
  const assistantTasks = [];
  const assistantTask = (async () => {
    if (!ASSISTANT) return;
    let seen = 0;
    while (!stopping()) {
      const file = join(WORK, "marks");
      const marks = existsSync(file) ? parseMarks(readFileSync(file, "utf8")) : [];
      while (seen < marks.length) {
        const index = seen + 1;
        const arm = marks[seen];
        seen += 1;
        if (arm.name !== "assistant-arm") continue;
        const builds = currentBuild ? [currentBuild] : [];
        const task = (async () => {
          const s = await readAssistant(`${WEB}/api/orgs/${ORG}/datasets/default/assistant`, {
            headers: { cookie: `er_session=${sessionToken}`, origin: new URL(WEB).origin },
            payload: { messages: [{ role: "user", content: "For this deployment resilience check, give a detailed explanation of how entity resolution identifies duplicate records and survives a blue/green deployment." }] },
            stopping,
            onOpen: () => writeFileSync(join(WORK, `assistant-ready-${String(index)}`), now()),
            onEvent: () => {
              if (currentBuild && !builds.includes(currentBuild)) builds.push(currentBuild);
            },
            drainIdleMs: DRAIN_IDLE_MS,
          });
          assistantStreams.push({ ...s, arm, builds });
        })();
        assistantTasks.push(task);
      }
      await sleep(100);
    }
  })();

  // --- the request rounds.
  const held = new Set();
  let round = 0;
  let lastHeld = 0;
  let lastV1 = 0;
  let lastLake = 0;
  let lastLog = 0;
  while (!stopping()) {
    const roundStart = Date.now();
    const path = DOCS[round % DOCS.length];
    round += 1;
    const doc = await fresh(`${WEB}${path}`);
    const html = doc.body?.toString("utf8") ?? "";
    const build = extractBuildId(html);
    if (build) {
      currentBuild = build;
      const b = buildMap.get(build) ?? { id: build, first: now(), last: null, documents: 0 };
      b.last = now();
      b.documents += 1;
      buildMap.set(build, b);
    }
    if (record("doc", path, doc, build)) {
      const assets = extractAssets(html);
      if (round <= DOCS.length) for (const a of assets) held.add(a);
      for (let i = 0; i < assets.length; i += 8) {
        const batch = assets.slice(i, i + 8);
        const rs = await Promise.all(batch.map((a) => fresh(`${WEB}${a}`)));
        rs.forEach((r, k) => record("asset", batch[k], r, build));
      }
    }
    if (Date.now() - lastHeld > 10_000 && held.size) {
      lastHeld = Date.now();
      const list = [...held];
      for (let i = 0; i < list.length; i += 8) {
        const batch = list.slice(i, i + 8);
        const rs = await Promise.all(batch.map((a) => fresh(`${WEB}${a}`)));
        rs.forEach((r, k) => record("held", batch[k], r));
      }
    }
    record("healthz", "/api/healthz", await fresh(`${WEB}/api/healthz`));
    if (Date.now() - lastV1 > 2000) {
      lastV1 = Date.now();
      record("v1", "dataset", await fresh(`${API}/v1/orgs/${ORG}/datasets/default`, { headers: auth }));
    }
    if (Date.now() - lastLake > 5000) {
      lastLake = Date.now();
      // From `stream`, never `default`: on a DuckDB-file catalog (every lake
      // in dev `ci`) a read and the probe's own runs lock each other out, so
      // reading `default` failed reads AND runs whether or not a deploy was
      // happening (#1742). A deploy's own lake_migrate on `stream` still
      // meets these reads, which is the collision a customer would see.
      record("v1-lake", "golden-records", await fresh(`${API}/v1/orgs/${ORG}/datasets/${STREAM_DS}/golden-records?limit=5`, { headers: auth, timeoutMs: 30_000 }));
    }
    if (Date.now() - lastLog > 30_000) {
      lastLog = Date.now();
      const fails = Object.values(tally).reduce((n, c) => n + c.fail, 0);
      console.log(`[run ${now()}] build=${String(currentBuild)} builds=${String(buildMap.size)} failures=${String(fails)} streams=${String(streams.length)} runs=${String(runs.length)}`);
    }
    await sleep(Math.max(0, ROUND_MS - (Date.now() - roundStart)));
  }

  console.log(`[run ${now()}] stop received; draining exports, runs and assistant streams`);
  await Promise.all([streamTask, runTask, assistantTask]);
  await Promise.all(assistantTasks);

  // The first release introduces this Service. Read it after the previous
  // colour has retired, using the same short-lived key as the rest of the probe.
  if (env("CHECK_CUSTOMER_API", "0") === "1") {
    record("customer-api", "dataset", await checkCustomerDataset(env("CUSTOMER_API_URL", "http://er-customer-api:8001"), ORG, KEY));
  }
  const marksFile = join(WORK, "marks");
  const marks = existsSync(marksFile) ? parseMarks(readFileSync(marksFile, "utf8")) : [];
  const verdict = summarize({ tally, failures, builds: [...buildMap.values()], streams, runs, assistantStreams, marks, start, end: now(), expectFlipBack: EXPECT_FLIPBACK });
  verdict.org = ORG;
  verdict.keyId = keyId;
  verdict.keyRole = keyRole;
  if (sessionToken) verdict.assistantSessionRevoked = await revokeAssistantSession(CONTROL_API, sessionToken);
  if (keyRole === "viewer") {
    verdict.keyRevoked = false;
  } else {
    const revoke = await call(API, "DELETE", `/v1/orgs/${ORG}/api-keys/${String(keyId)}`, KEY);
    verdict.keyRevoked = revoke.status >= 200 && revoke.status < 300;
  }
  writeFileSync(join(WORK, "verdict.json"), JSON.stringify(verdict, null, 2));
  console.log(`PROBE_VERDICT ${JSON.stringify(verdict)}`);
  return exitCodeFor(verdict);
}

// ---------------------------------------------------------------------- main

// Main only when invoked directly — compared by REAL path, because a ConfigMap
// mounts this file as a symlink into `..data/`, Node resolves the symlink for
// `import.meta.url`, and a plain comparison with argv[1] is then false: the
// script exited 0 having done nothing, which reads exactly like a clean probe.
const invokedDirectly = (() => {
  try {
    return realpathSync(process.argv[1] ?? "") === realpathSync(fileURLToPath(import.meta.url));
  } catch {
    return false;
  }
})();
if (invokedDirectly) {
  const mode = process.argv[2];
  // `report <verdict-file>` runs on the CI runner (deploy-probe.sh stop), not
  // in the cluster: judge the verdict against KNOWN_GAPS with the tickets
  // PROBE_OPEN_TICKETS names as open, print it, append it to the step
  // summary, and exit with the judged verdict's code. A FILE, not an argv
  // string: one argument is capped at 128 KiB on Linux, and a verdict with
  // a long failure list passes that.
  const report = async () => {
    const src = process.argv[3] ?? "";
    const raw = src.trimStart().startsWith("{") ? src : readFileSync(src, "utf8");
    const open = (process.env.PROBE_OPEN_TICKETS ?? "").split(/[\s,]+/).filter(Boolean).map(Number);
    const v = judge(JSON.parse(raw), open);
    const md = renderReport(v);
    process.stdout.write(md);
    if (process.env.GITHUB_STEP_SUMMARY) writeFileSync(process.env.GITHUB_STEP_SUMMARY, md, { flag: "a" });
    return exitCodeFor(v);
  };
  // `known-tickets`: the tickets KNOWN_GAPS names, one per line, for
  // deploy-probe.sh to look up.
  const knownTickets = async () => {
    process.stdout.write(`${[...new Set(KNOWN_GAPS.map((k) => k.ticket))].join("\n")}\n`);
    return 0;
  };
  const modes = { setup: () => setup().then(() => 0), run, report, "known-tickets": knownTickets };
  const task = modes[mode]?.() ?? Promise.reject(new Error("usage: deploy-probe.mjs setup|run|report <verdict-file>|known-tickets"));
  task.then(
    (code) => process.exit(code),
    (e) => {
      console.error(`deploy-probe ${String(mode)}: ${e instanceof Error ? e.message : String(e)}`);
      process.exit(2);
    },
  );
}
