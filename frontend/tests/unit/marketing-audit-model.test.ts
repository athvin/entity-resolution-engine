import { describe, expect, it } from "vitest";

import {
  progressOf,
  momentAt,
  AUDIT_MOMENTS,
  AI_FLOOR,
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
  aiCalls,
  allCalls,
  allStatuses,
  answerHeadline,
  callOn,
  creditFor,
  entitiesAt,
  entityCount,
  historyAt,
  longestHistory,
  nextRunAt,
  pendingPairs,
  percent,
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
const TICK: AuditAction = { type: "tick", ticked: true };
const UNMERGE: AuditAction = { type: "unmerge" };
const call = (pair: PairId, made: Call): AuditAction => ({ type: "decide", pair, call: made });
const takeBack = (pair: PairId): AuditAction => ({ type: "takeBack", pair });
const undo = (pair: PairId): AuditAction => ({ type: "undo", pair });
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
/** "Play it for me": AI deciding within the policy, the unsure one kept apart by the person. */
const usual: AuditAction[] = [
  ADVANCE,
  AI_ON,
  call("fennick", "apart"),
  ADVANCE,
  TICK,
  UNMERGE,
  ADVANCE,
];
/**
 * A path through every kind of call: the person's with AI off, the AI's
 * within the policy, an undo and the person's call after it, a take-back the
 * policy then decides, and the pair the AI left.
 */
const mixed: AuditAction[] = [
  ADVANCE,
  call("meridian", "apart"),
  AI_ON,
  undo("wrenfield"),
  call("wrenfield", "merge"),
  takeBack("meridian"),
  call("fennick", "merge"),
  ADVANCE,
];
const PATHS = [byHand("merge"), byHand("apart"), usual, mixed];
const everyFrame = (): AuditState[] => [AUDIT_START, ...PATHS.flatMap(frames)];

/**
 * The film says the AI acted only where it did (#1613): a sentence where the
 * AI is the one acting may appear only while the policy lets it decide, and
 * only about a pair it decided.
 */
const AI_ACTS =
  /\bAI\s+(?:decides|decided|merges|merged|resolves|resolved|acts|acted|writes|wrote|applies|applied)\b|\b(?:decided|merged|resolved|applied)\s+by\s+(?:the\s+)?AI\b|\bautomatically\b/i;

describe("the home audit", () => {
  // The film says these numbers out loud; the arithmetic has to agree with them.
  it("puts the close pair in the review band and the London record over auto-join", () => {
    expect(CLOSE_SCORE).toBe("0.93");
    expect(decide(CLOSE_PROBABILITY, MERIDIAN_THRESHOLDS)).toBe("review");
    // Name and domain agree, the London number cleans to nothing and the
    // address differs: 0.97, over auto-join, and wrong (#1675).
    expect(WRONG_SCORE).toBe("0.97");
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
    expect(callOn(merged, "meridian")).toEqual({
      pair: "meridian",
      call: "merge",
      by: "you",
      ai: null,
    });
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

  // The capability the scene must not run ahead of (#1613): AI decides only
  // once the visitor turns the policy on, only the pairs it answered at or
  // over the floor, never the one it is not sure about, and time writes
  // nothing.
  it("lets AI decide only within the policy, once the visitor turns it on", () => {
    expect(AI_FLOOR).toBe(0.85);
    expect(percent(AI_FLOOR)).toBe("85%");
    const off = play(ADVANCE);
    expect(off.mode).toBe("you");
    expect(aiCalls(off)).toEqual([]);

    const on = play(ADVANCE, AI_ON);
    expect(on.mode).toBe("ai");
    expect(aiCalls(on)).toEqual([
      { pair: "meridian", call: "merge", by: "ai" },
      { pair: "wrenfield", call: "apart", by: "ai" },
    ]);
    expect(on.calls).toEqual([]);
    expect(entityCount(on)).toBe(5);
    expect(pendingPairs(on).map((pair) => pair.id)).toEqual(["fennick"]);
    expect(statusAt(on)).toBe(
      "AI decided 2 pairs at 85% sure or more, each marked as its own and undoable. It is not sure about Fennick & Rowe (55%), so that call is yours.",
    );
    // Time never decides, and the AI never decides the pair it is not sure about.
    expect(reduceAudit(on, ADVANCE)).toBe(on);
    for (const state of everyFrame()) {
      for (const made of aiCalls(state)) {
        const pair = GREY_PAIRS.find((candidate) => candidate.id === made.pair);
        expect(pair?.ai.verdict).toBe(made.call);
        expect(pair?.ai.confidence).toBeGreaterThanOrEqual(AI_FLOOR);
      }
      expect(aiCalls(state).some((made) => made.pair === "fennick")).toBe(false);
      if (state.mode === "you") expect(aiCalls(state)).toEqual([]);
    }
    // Turning the policy off hands its decisions back to the person.
    const handedBack = reduceAudit(on, { type: "mode", mode: "you" });
    expect(aiCalls(handedBack)).toEqual([]);
    expect(pendingPairs(handedBack)).toHaveLength(3);
    expect(entityCount(handedBack)).toBe(6);

    const unsure = GREY_PAIRS.filter((pair) => pair.ai.verdict === "unsure");
    expect(unsure).toHaveLength(1);
    const [left] = unsure;
    expect(left && answerHeadline(left)).toContain("left for you");
  });

  it("credits each call to whoever made it, and an undo is for good", () => {
    const on = play(ADVANCE, AI_ON);
    const meridian = callOn(on, "meridian");
    expect(meridian && creditFor(meridian)).toBe("Decided by AI · 91% sure");
    expect(historyAt(on).slice(0, 2)).toEqual([
      {
        who: "AI",
        what: "merged Meridian Supply (91% sure: the name and street agree). Always-match rule written.",
      },
      {
        who: "AI",
        what: "kept Wrenfield separate (87% sure: two practices in one building). Never-match rule written.",
      },
    ]);

    const undone = reduceAudit(on, undo("meridian"));
    expect(pendingPairs(undone).map((pair) => pair.id)).toEqual(["meridian", "fennick"]);
    expect(entityCount(undone)).toBe(6);
    expect(statusAt(undone)).toMatch(
      /^You undid the AI's decision on Meridian Supply\. It is back with you, and AI will not decide it again\./,
    );
    // Off and on again, or a lower bar, never brings the AI back to it.
    const again = [{ type: "mode", mode: "you" } as const, AI_ON].reduce(reduceAudit, undone);
    expect(callOn(again, "meridian")).toBeUndefined();

    const mine = reduceAudit(undone, call("meridian", "apart"));
    const made = callOn(mine, "meridian");
    expect(made).toEqual({ pair: "meridian", call: "apart", by: "you", ai: "undone" });
    expect(made && creditFor(made)).toBe("Your call · AI's undone");
    expect(historyAt(mine).at(-1)?.what).toBe(
      "kept Meridian Supply separate, after undoing the AI's decision. Never-match rule written.",
    );
    // Only the AI's decision can be undone, and only the person's call taken back.
    expect(reduceAudit(mine, undo("meridian"))).toBe(mine);
    expect(reduceAudit(on, takeBack("wrenfield"))).toBe(on);

    const leftToYou = reduceAudit(on, call("fennick", "apart"));
    const fennick = callOn(leftToYou, "fennick");
    expect(fennick && creditFor(fennick)).toBe("Your call · AI left it to you");
    expect(leftToYou.scene).toBe("called");
    expect(statusAt(leftToYou)).toBe(
      "Queue clear: 3 rules written (2 by AI), and these 6 records are now 5 entities. Any call can be taken back or undone.",
    );

    // Every entry is credited to whoever made it.
    for (const state of everyFrame()) {
      for (const entry of historyAt(state).slice(0, allCalls(state).length)) {
        expect(["AI", "You"]).toContain(entry.who);
      }
      for (const made of state.calls) expect(creditFor(made)).toMatch(/^Your call/);
    }
  });

  it("takes a call back: the rule goes, the pair returns to the top, the count is restored", () => {
    const merged = play(ADVANCE, call("meridian", "merge"));
    const back = reduceAudit(merged, takeBack("meridian"));
    expect(back.calls).toEqual([]);
    expect(rulesAt(back)).toEqual([]);
    expect(entityCount(back)).toBe(6);
    expect(pendingPairs(back)[0]?.id).toBe("meridian");

    // Undoing one of the AI's decisions on a cleared queue reopens it.
    const clear = play(ADVANCE, AI_ON, call("fennick", "apart"));
    expect(clear.scene).toBe("called");
    const reopened = reduceAudit(clear, undo("wrenfield"));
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
    expect(allCalls(AUDIT_POSTER).map(creditFor)).toEqual([
      "Decided by AI · 91% sure",
      "Decided by AI · 87% sure",
      "Your call · AI left it to you",
    ]);
  });

  it("fills in the usual calls when the rail jumps ahead, and starts clean when it jumps back", () => {
    const ahead = reduceAudit(AUDIT_START, { type: "jump", step: 3 });
    expect(ahead).toMatchObject({ scene: "holds", ticked: true });
    expect(allCalls(ahead).map((made) => [made.pair, made.call])).toEqual(
      allCalls(AUDIT_POSTER).map((made) => [made.pair, made.call]),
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
  it("scrolls through every scene in order and ends on the poster", () => {
    expect(AUDIT_MOMENTS.map((moment) => moment.scene)).toEqual([
      "zone",
      "call",
      "call",
      "called",
      "audit",
      "audit",
      "unmerged",
      "holds",
    ]);
    expect(AUDIT_MOMENTS.at(-1)).toEqual(AUDIT_POSTER);
    expect(momentAt(-1)).toBe(0);
    expect(momentAt(2)).toBe(AUDIT_MOMENTS.length - 1);
    // Where the rail sends the reader is the step it names.
    for (const step of [0, 1, 2, 3])
      expect(stepOf(AUDIT_MOMENTS[momentAt(progressOf(step))]?.scene ?? "zone")).toBe(step);
  });

  it("scrolling keeps a visitor's own calls and never undoes what they did ahead of it", () => {
    const scrub = (state: AuditState, moment: number, from: number) =>
      reduceAudit(state, { type: "scrub", moment, from, touched: true });
    const kept = reduceAudit(AUDIT_MOMENTS[1] ?? AUDIT_START, {
      type: "decide",
      pair: "meridian",
      call: "apart",
    });
    expect(scrub(kept, 3, 1)).toBe(kept);
    const later = scrub(kept, 4, 3);
    expect(later.calls).toContainEqual(
      expect.objectContaining({ pair: "meridian", call: "apart" }),
    );
    const split = reduceAudit(reduceAudit(later, { type: "tick", ticked: true }), {
      type: "unmerge",
    });
    expect(scrub(split, 5, 4)).toBe(split);
    expect(scrub(split, 0, 1)).toEqual(AUDIT_START);
  });

  it("narrates every moment without claiming an automatic flag", () => {
    for (const state of everyFrame()) {
      const status = statusAt(state);
      expect(status.length).toBeGreaterThan(30);
      expect(status).not.toMatch(/flagged|detected|automatically found/i);
    }
  });

  it("says the AI acts only where the policy let it", () => {
    for (const state of everyFrame()) {
      const status = statusAt(state);
      // With the policy off, nothing says the AI acted.
      if (state.mode === "you") expect(status).not.toMatch(AI_ACTS);
      // The AI's own history lines and credits name only pairs it decided.
      for (const [index, made] of allCalls(state).entries()) {
        const entry = historyAt(state)[index];
        if (made.by === "ai") {
          expect(entry?.who).toBe("AI");
          expect(creditFor(made)).toMatch(/^Decided by AI · \d+% sure$/);
        } else {
          expect(entry?.who).toBe("You");
          expect(`${creditFor(made)} ${entry?.what ?? ""}`).not.toMatch(AI_ACTS);
        }
      }
    }
    // The answers themselves never claim to have acted, and the switch says
    // exactly what it turns on.
    for (const pair of GREY_PAIRS) expect(pair.ai.reason).not.toMatch(AI_ACTS);
    expect(MODE_LABEL).toEqual({ you: "You decide", ai: "Let AI decide" });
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
    for (const domain of [MERIDIAN_LTD.raw.domain, ...MERIDIAN_SOURCES.map((s) => s.raw.domain)])
      expect(domain.toLowerCase().endsWith(".example")).toBe(true);
    expect(RECORD.ltd.name.startsWith(MERIDIAN_NAME)).toBe(true);
    // The queue's other pairs carry names and places only: no contact details
    // that could belong to someone.
    for (const pair of GREY_PAIRS)
      for (const record of pair.records)
        expect(`${record.name} ${record.detail}`).not.toMatch(/@|\d{3}[ .-]\d{4}/);
  });
});
