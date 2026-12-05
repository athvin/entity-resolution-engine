import { describe, expect, it } from "vitest";

import {
  AI_CONFIDENT,
  AUDIT_POSTER,
  AUDIT_START,
  CALL_LABEL,
  CLOSE_PROBABILITY,
  CLOSE_SCORE,
  GREY_PAIRS,
  MODE_LABEL,
  QUEUE_RECORDS,
  RECORD,
  WRONG_PROBABILITY,
  WRONG_SCORE,
  ZONE_PAIRS,
  ZONE_WIDTHS,
  allStatuses,
  callOn,
  creditFor,
  entitiesAt,
  entityCount,
  historyAt,
  longestHistory,
  nextRunAt,
  pendingPairs,
  recommendationHeadline,
  reduceAudit,
  rulesAt,
  statusAt,
  stepOf,
  waits,
  zonePosition,
  type AuditAction,
  type AuditScene,
  type AuditState,
  type Call,
  type PairId,
} from "@/components/marketing/scene/audit-model";
import {
  MERIDIAN_APART_ENTITY,
  MERIDIAN_ENTITY,
  MERIDIAN_LTD,
  MERIDIAN_LTD_ENTITY,
  MERIDIAN_NAME,
  MERIDIAN_SOURCES,
  MERIDIAN_THRESHOLDS,
} from "@/components/marketing/scene/meridian";
import { decide } from "@/components/marketing/scene/score";

const ADVANCE: AuditAction = { type: "advance" };
const AI_ON: AuditAction = { type: "mode", mode: "ai" };
const ACCEPT: AuditAction = { type: "acceptConfident" };
const TICK: AuditAction = { type: "tick", ticked: true };
const UNMERGE: AuditAction = { type: "unmerge" };
const call = (pair: PairId, made: Call): AuditAction => ({ type: "decide", pair, call: made });
const takeBack = (pair: PairId): AuditAction => ({ type: "takeBack", pair });
const play = (...actions: AuditAction[]) => actions.reduce(reduceAudit, AUDIT_START);
/** Every moment a run of actions passes through, in order. */
const frames = (actions: AuditAction[]) => actions.map((_, i) => play(...actions.slice(0, i + 1)));

/** The visitor deciding all three by hand, with Meridian's pair going `meridian`. */
const byHand = (meridian: Call): AuditAction[] => [
  ADVANCE,
  call("meridian", meridian),
  call("wrenfield", "apart"),
  call("fennick", "apart"),
  ADVANCE,
  TICK,
  UNMERGE,
  ADVANCE,
];
/** "Play it for me": AI on, the confident ones accepted, the unsure one kept apart. */
const usual: AuditAction[] = [
  ADVANCE,
  AI_ON,
  ACCEPT,
  call("fennick", "apart"),
  ADVANCE,
  TICK,
  UNMERGE,
  ADVANCE,
];
/** A path through every kind of call: an override, an acceptance, a take-back. */
const mixed: AuditAction[] = [
  ADVANCE,
  AI_ON,
  call("meridian", "apart"),
  ACCEPT,
  takeBack("meridian"),
  call("meridian", "merge"),
  call("fennick", "merge"),
  ADVANCE,
];
const PATHS = [byHand("merge"), byHand("apart"), usual, mixed];
const everyFrame = (): AuditState[] => [AUDIT_START, ...PATHS.flatMap(frames)];

/**
 * The film says nothing that runs ahead of the product: today AI recommends
 * and a person decides (#1613 is what would let it decide within a policy).
 * Any sentence where the AI is the one acting fails here.
 */
const AI_ACTS =
  /\bAI\s+(?:decides|decided|merges|merged|resolves|resolved|acts|acted|writes|wrote|applies|applied)\b|\b(?:decided|merged|resolved|applied)\s+by\s+(?:the\s+)?AI\b|\bautomatically\b/i;

describe("the home audit", () => {
  // The film says these numbers out loud; the arithmetic has to agree with them.
  it("puts the close pair in the review band and the London record over auto-join", () => {
    expect(CLOSE_SCORE).toBe("0.93");
    expect(decide(CLOSE_PROBABILITY, MERIDIAN_THRESHOLDS)).toBe("review");
    expect(WRONG_SCORE).toBe("0.99");
    expect(decide(WRONG_PROBABILITY, MERIDIAN_THRESHOLDS)).toBe("join");
  });

  it("drops the review queue's three pairs in the band, one of them Meridian's", () => {
    const review = ZONE_PAIRS.filter((pair) => decide(pair.p, MERIDIAN_THRESHOLDS) === "review");
    expect(review.map((pair) => pair.p).sort()).toEqual(GREY_PAIRS.map((pair) => pair.p).sort());
    expect(ZONE_PAIRS.filter((pair) => pair.meridian)).toEqual([
      { p: CLOSE_PROBABILITY, meridian: true },
    ]);
    for (const pair of GREY_PAIRS) expect(pair.score).toBe(pair.p.toFixed(2));
    expect(QUEUE_RECORDS).toBe(6);
  });

  it("draws the thresholds where the scale's zones meet, in score order", () => {
    expect(zonePosition(MERIDIAN_THRESHOLDS.review)).toBeCloseTo(ZONE_WIDTHS.separate, 10);
    expect(zonePosition(MERIDIAN_THRESHOLDS.autoJoin)).toBeCloseTo(
      ZONE_WIDTHS.separate + ZONE_WIDTHS.review,
      10,
    );
    expect(zonePosition(0)).toBe(0);
    expect(zonePosition(1)).toBeCloseTo(1, 10);
    const xs = ZONE_PAIRS.map((pair) => zonePosition(pair.p));
    expect(xs).toEqual([...xs].sort((a, b) => a - b));
  });

  it("waits at the two decisions and plays everything else", () => {
    const scenes: AuditScene[] = ["zone", "call", "called", "audit", "unmerged", "holds"];
    expect(scenes.filter(waits)).toEqual(["call", "audit"]);
    expect(scenes.map(stepOf)).toEqual([0, 1, 1, 2, 2, 3]);
    // Time never makes a decision: advancing a waiting moment changes nothing.
    const waiting = play(ADVANCE);
    expect(waiting.scene).toBe("call");
    expect(reduceAudit(waiting, ADVANCE)).toBe(waiting);
  });

  it("records Merge as an always-match rule, and the entity count drops by one", () => {
    const merged = play(ADVANCE, call("meridian", "merge"));
    expect(merged.scene).toBe("call");
    expect(callOn(merged, "meridian")).toEqual({ pair: "meridian", call: "merge", ai: null });
    expect(rulesAt(merged)).toEqual([
      { kind: "always", a: "salesforce", b: "api", why: "your review call" },
    ]);
    expect(entitiesAt(merged)).toEqual([
      { id: MERIDIAN_ENTITY, name: MERIDIAN_NAME, members: ["salesforce", "csv", "api"] },
    ]);
    expect(entityCount(AUDIT_START)).toBe(6);
    expect(entityCount(merged)).toBe(5);
    // The next pair comes to the top of the stack.
    expect(pendingPairs(merged).map((pair) => pair.id)).toEqual(["wrenfield", "fennick"]);
  });

  it("records Keep separate as a never-match rule, and the count stays", () => {
    const kept = play(ADVANCE, call("meridian", "apart"));
    expect(rulesAt(kept)).toEqual([
      { kind: "never", a: "salesforce", b: "api", why: "your review call" },
    ]);
    expect(entitiesAt(kept).map((entity) => entity.id)).toEqual([
      MERIDIAN_ENTITY,
      MERIDIAN_APART_ENTITY,
    ]);
    expect(entityCount(kept)).toBe(6);
  });

  it("moves on only once the queue is clear", () => {
    const two = play(ADVANCE, call("meridian", "merge"), call("wrenfield", "apart"));
    expect(two.scene).toBe("call");
    const clear = reduceAudit(two, call("fennick", "merge"));
    expect(clear.scene).toBe("called");
    expect(entityCount(clear)).toBe(4);
    expect(statusAt(clear)).toContain("now 4 entities");
    // A pair takes one call: a second press on a decided pair changes nothing.
    expect(reduceAudit(two, call("meridian", "apart"))).toBe(two);
  });

  // The capability the scene must not run ahead of: AI recommends, the person
  // decides. Turning AI on shows recommendations and writes nothing; time
  // writes nothing; only the visitor's press does, and the low-confidence
  // pair is never accepted for them.
  it("lets AI recommend but never decide", () => {
    const on = play(ADVANCE, AI_ON);
    expect(on.mode).toBe("ai");
    expect(on.calls).toEqual([]);
    expect(entityCount(on)).toBe(6);
    expect(reduceAudit(on, ADVANCE)).toBe(on);

    const accepted = reduceAudit(on, ACCEPT);
    expect(accepted.calls).toEqual([
      { pair: "meridian", call: "merge", ai: "accepted" },
      { pair: "wrenfield", call: "apart", ai: "accepted" },
    ]);
    expect(accepted.scene).toBe("call");
    expect(pendingPairs(accepted).map((pair) => pair.id)).toEqual(["fennick"]);
    expect(statusAt(accepted)).toMatch(/^AI is not sure about Fennick & Rowe .* left for you/);
    // Nothing confident is left, so a second accept does nothing.
    expect(reduceAudit(accepted, ACCEPT)).toBe(accepted);
    // With AI off there is nothing to accept.
    expect(reduceAudit(play(ADVANCE), ACCEPT)).toEqual(play(ADVANCE));

    const confident = GREY_PAIRS.filter((pair) => pair.ai.verdict !== "unsure");
    for (const pair of confident) expect(pair.ai.confidence).toBeGreaterThanOrEqual(AI_CONFIDENT);
    const unsure = GREY_PAIRS.filter((pair) => pair.ai.verdict === "unsure");
    expect(unsure).toHaveLength(1);
    const [left] = unsure;
    expect(left && recommendationHeadline(left)).toContain("left for you");
  });

  it("credits every call to the person, and says when they overrode the AI", () => {
    const overridden = play(ADVANCE, AI_ON, call("meridian", "apart"));
    expect(callOn(overridden, "meridian")?.ai).toBe("overridden");
    const unsure = play(ADVANCE, AI_ON, ACCEPT, call("fennick", "merge"));
    expect(callOn(unsure, "fennick")?.ai).toBeNull();
    for (const state of everyFrame()) {
      for (const made of state.calls) expect(creditFor(made)).toMatch(/you|your/i);
      const entries = historyAt(state).slice(0, state.calls.length);
      expect(entries.every((entry) => entry.who === "You")).toBe(true);
    }
    expect(historyAt(overridden)[0]?.what).toBe(
      "kept Meridian Supply separate, against the AI recommendation. Never-match rule written.",
    );
  });

  it("takes a call back: the rule goes, the pair returns to the top, the count is restored", () => {
    const merged = play(ADVANCE, call("meridian", "merge"));
    const back = reduceAudit(merged, takeBack("meridian"));
    expect(back.calls).toEqual([]);
    expect(rulesAt(back)).toEqual([]);
    expect(entityCount(back)).toBe(6);
    expect(pendingPairs(back)[0]?.id).toBe("meridian");

    // Taking one back from a cleared queue reopens it.
    const clear = play(ADVANCE, AI_ON, ACCEPT, call("fennick", "apart"));
    expect(clear.scene).toBe("called");
    const reopened = reduceAudit(clear, takeBack("wrenfield"));
    expect(reopened.scene).toBe("call");
    expect(pendingPairs(reopened).map((pair) => pair.id)).toEqual(["wrenfield"]);
    // A pair with no call has nothing to take back.
    expect(reduceAudit(back, takeBack("meridian"))).toBe(back);
  });

  it("unmerges only a selected record, writing one never-match rule against a member that stays", () => {
    const audit = play(
      ADVANCE,
      call("meridian", "merge"),
      call("wrenfield", "apart"),
      call("fennick", "apart"),
      ADVANCE,
    );
    expect(audit.scene).toBe("audit");
    expect(entitiesAt(audit)[0].members).toContain("ltd");
    // Nothing selected, nothing unmerged.
    expect(reduceAudit(audit, UNMERGE)).toBe(audit);

    const unmerged = reduceAudit(reduceAudit(audit, TICK), UNMERGE);
    expect(unmerged.scene).toBe("unmerged");
    const written = rulesAt(unmerged).filter((rule) => rule.why === "your unmerge");
    expect(written).toHaveLength(1);
    const [rule] = written;
    expect(rule).toMatchObject({ kind: "never", a: "ltd" });
    const [kept, ...others] = entitiesAt(unmerged);
    expect(kept.members).not.toContain("ltd");
    expect(kept.members).toContain(rule?.b);
    expect(others.map((entity) => entity.id)).toContain(MERIDIAN_LTD_ENTITY);
  });

  for (const meridian of ["merge", "apart"] as const) {
    it(`holds both rules on the next run after "${CALL_LABEL[meridian]}"`, () => {
      const holds = frames(byHand(meridian)).at(-1);
      expect(holds?.scene).toBe("holds");
      if (!holds) return;
      const [ltd, close] = nextRunAt(holds);
      expect(ltd).toMatchObject({ score: WRONG_SCORE, kind: "never" });
      expect(close).toMatchObject({
        score: CLOSE_SCORE,
        kind: meridian === "merge" ? "always" : "never",
      });
      expect(historyAt(holds).map((entry) => entry.who)).toEqual([
        "You",
        "You",
        "You",
        "Import",
        "You",
        "Reconcile",
        "Next run",
      ]);
    });
  }

  it("ends the usual path, Play it for me, on the poster", () => {
    expect(frames(usual).at(-1)).toEqual(AUDIT_POSTER);
    expect(AUDIT_POSTER.calls.map(creditFor)).toEqual([
      "AI recommended · you accepted",
      "AI recommended · you accepted",
      "Your call",
    ]);
  });

  it("fills in the usual calls when the rail jumps ahead, and starts clean when it jumps back", () => {
    const ahead = reduceAudit(AUDIT_START, { type: "jump", step: 3 });
    expect(ahead).toMatchObject({ scene: "holds", ticked: true });
    expect(ahead.calls.map((made) => [made.pair, made.call])).toEqual(
      AUDIT_POSTER.calls.map((made) => [made.pair, made.call]),
    );
    expect(reduceAudit(AUDIT_POSTER, { type: "jump", step: 0 })).toEqual(AUDIT_START);
    expect(reduceAudit(AUDIT_POSTER, { type: "jump", step: 1 })).toMatchObject({
      scene: "call",
      calls: [],
    });
    // A jump keeps the calls the visitor made.
    const apart = play(ADVANCE, call("meridian", "apart"));
    const jumped = reduceAudit(apart, { type: "jump", step: 2 });
    expect(jumped.scene).toBe("audit");
    expect(callOn(jumped, "meridian")?.call).toBe("apart");
    expect(pendingPairs(jumped)).toEqual([]);
  });

  // The status line is the film's narration for a screen reader, so every
  // moment says something, and nothing claims the product flagged the record
  // by itself: the person auditing finds it.
  it("narrates every moment without claiming an automatic flag", () => {
    for (const state of everyFrame()) {
      const status = statusAt(state);
      expect(status.length).toBeGreaterThan(30);
      expect(status).not.toMatch(/flagged|detected|automatically found/i);
    }
  });

  it("never says the AI acts on its own", () => {
    const copy = [
      ...Object.values(MODE_LABEL),
      ...GREY_PAIRS.flatMap((pair) => [pair.ai.reason, recommendationHeadline(pair)]),
      ...everyFrame()
        .filter((state) => state.scene === "call" || state.scene === "called")
        .flatMap((state) => [statusAt(state), ...historyAt(state).map((entry) => entry.what)]),
      ...everyFrame().flatMap((state) => state.calls.map(creditFor)),
    ];
    for (const line of copy) expect(line).not.toMatch(AI_ACTS);
    expect(MODE_LABEL.ai).not.toMatch(/decide/i);
    // The detector notices what it is for.
    expect("AI decides the gray zone").toMatch(AI_ACTS);
    expect("merged by AI").toMatch(AI_ACTS);
  });

  it("reserves room for every sentence the status line and the history can say", () => {
    const statuses = new Set(allStatuses());
    for (const state of everyFrame()) expect(statuses).toContain(statusAt(state));
    const longest = longestHistory();
    for (const state of everyFrame()) {
      const history = historyAt(state);
      expect(history.length).toBeLessThanOrEqual(longest.length);
    }
    const chars = (entries: { what: string }[]) =>
      entries.reduce((sum, entry) => sum + entry.what.length, 0);
    for (const state of everyFrame())
      expect(chars(historyAt(state))).toBeLessThanOrEqual(chars(longest));
  });

  it("is about fictional records only", () => {
    // Ofcom reserves 020 7946 0000–0999 for drama.
    expect(MERIDIAN_LTD.raw.phone).toMatch(/^\+44 20 7946 0\d{3}$/);
    for (const email of [MERIDIAN_LTD.raw.email, ...MERIDIAN_SOURCES.map((s) => s.raw.email)])
      expect(email.toLowerCase().endsWith(".example")).toBe(true);
    expect(RECORD.ltd.name.startsWith(MERIDIAN_NAME)).toBe(true);
    // The queue's other pairs carry names and places only: no contact details
    // that could belong to someone.
    for (const pair of GREY_PAIRS)
      for (const record of pair.records)
        expect(`${record.name} ${record.detail}`).not.toMatch(/@|\d{3}[ .-]\d{4}/);
  });
});
