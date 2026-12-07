import { describe, expect, it } from "vitest";

import publicDoc from "@/lib/api/openapi.public.json";
import { GREY_PAIRS, type PairId } from "@/components/marketing/scene/audit-model";
import {
  DEFAULT_FLOOR,
  DEFAULT_POLICY,
  DESK_START,
  FLOOR_RANGE,
  MAX_DECISIONS_PER_RUN,
  MODES,
  POLICY_CALLS,
  answerHeadline,
  asksAi,
  configLines,
  confidenceText,
  longestStatuses,
  outcomeLabel,
  outcomeLabels,
  reduceDesk,
  resolves,
  rowsOf,
  switchBody,
  tallyOf,
  unaskedReason,
  type DeskAction,
  type DeskState,
  type Policy,
} from "@/components/marketing/scene/review-policy-model";

const doc = publicDoc as unknown as { paths: Record<string, Record<string, unknown> | undefined> };

const play = (...actions: DeskAction[]) => actions.reduce(reduceDesk, DESK_START);
const DECIDE: DeskAction = { type: "mode", mode: "decide" };
const floor = (value: number): DeskAction => ({ type: "floor", floor: value });
const outcomeOf = (state: DeskState, pair: PairId) => {
  const row = rowsOf(state).find((candidate) => candidate.pair.id === pair);
  if (!row) throw new Error(`no row ${pair}`);
  return row.outcome;
};
/** Who resolved each pair, in queue order: "ai", "you" or null (waiting). */
const who = (state: DeskState) => rowsOf(state).map((row) => row.outcome.by);

/** Every policy the desk can be set to, at the floors that change something. */
const POLICIES: Policy[] = MODES.flatMap((mode) =>
  [FLOOR_RANGE.min, 85, 87, 88, DEFAULT_FLOOR, 91, 92, FLOOR_RANGE.max].flatMap((value) =>
    [true, false].map((aiOn) => ({ mode: mode.key, floor: value, aiOn })),
  ),
);

/** Every state those policies reach, with each pair undone, called, or left. */
const everyState = (): DeskState[] =>
  POLICIES.flatMap((policy) => {
    const base: DeskState = { ...DESK_START, policy };
    const undone = GREY_PAIRS.map((pair): DeskState => ({
      ...base,
      undone: [pair.id],
      said: DESK_START.said,
    }));
    const called = GREY_PAIRS.flatMap((pair) =>
      (["merge", "apart"] as const).map((call): DeskState => ({
        ...base,
        calls: [{ pair: pair.id, call }],
      })),
    );
    return [base, ...undone, ...called];
  });

/**
 * The AI is said to act only where it does: a label or a sentence that has the
 * AI deciding, merging or resolving must come from a pair the policy resolved.
 */
const AI_ACTS =
  /\bAI\s+(?:decides|decided|merges|merged|resolves|resolved|acts|acted)\b|\b(?:decided|merged|resolved)\s+by\s+(?:the\s+)?AI\b|\bautomatically\b/i;

describe("the policy desk's model", () => {
  it("speaks the product's policy: its modes, its defaults, its cap", () => {
    // er-config `AiReviewMode` and `AiReviewPolicy`'s defaults.
    expect(MODES.map((mode) => mode.key)).toEqual(["off", "recommend", "decide"]);
    expect(DEFAULT_POLICY).toEqual({ mode: "off", floor: 90, aiOn: true });
    expect(confidenceText(DEFAULT_FLOOR)).toBe("0.9");
    expect(MAX_DECISIONS_PER_RUN).toBe(200);
    expect(confidenceText(85)).toBe("0.85");
  });

  it("opens on the default: off, and every pair waits for a person", () => {
    expect(DESK_START.policy).toEqual(DEFAULT_POLICY);
    expect(who(DESK_START)).toEqual([null, null, null]);
    expect(rowsOf(DESK_START).every((row) => !row.answered)).toBe(true);
    expect(DESK_START.said).toBe(
      "Off, the default: no AI looks at the queue, and 3 pairs wait for a person.",
    );
  });

  // er-server `disposition`: only decide, with AI on, at or above the floor,
  // resolves; "not sure" never does.
  it("resolves a pair only in decide, with AI on, at or above the floor", () => {
    for (const policy of POLICIES) {
      for (const pair of GREY_PAIRS) {
        const expected =
          policy.mode === "decide" &&
          policy.aiOn &&
          pair.ai.verdict !== "unsure" &&
          pair.ai.confidence * 100 >= policy.floor - 1e-9;
        expect(resolves(policy, pair), `${pair.id} under ${JSON.stringify(policy)}`).toBe(expected);
      }
    }
    // The one pair the AI is not sure about stays with a person at any floor.
    const unsure = GREY_PAIRS.filter((pair) => pair.ai.verdict === "unsure");
    expect(unsure.map((pair) => pair.id)).toEqual(["fennick"]);
    expect(outcomeOf(play(DECIDE, floor(FLOOR_RANGE.min)), "fennick").by).toBeNull();
  });

  it("decides the confident pairs at the default floor and leaves the rest with its answer", () => {
    const state = play(DECIDE);
    // Meridian 91% match; Wrenfield 87% keep separate; Fennick not sure.
    expect(who(state)).toEqual(["ai", null, null]);
    expect(outcomeOf(state, "meridian")).toEqual({ by: "ai", call: "merge" });
    expect(outcomeOf(state, "wrenfield")).toEqual({ by: null, why: "below" });
    expect(outcomeOf(state, "fennick")).toEqual({ by: null, why: "unsure" });
    expect(rowsOf(state).every((row) => row.answered)).toBe(true);
    expect(state.said).toBe(
      "Decide at 90% sure or more: after a run, AI decides 1 pair, and 2 pairs wait for a person with its answer.",
    );
    // Lower the floor past Wrenfield's 87% and it is decided too: kept separate.
    const lower = reduceDesk(state, floor(87));
    expect(who(lower)).toEqual(["ai", "ai", null]);
    expect(outcomeOf(lower, "wrenfield")).toEqual({ by: "ai", call: "apart" });
    expect(who(reduceDesk(state, floor(92)))).toEqual([null, null, null]);
  });

  it("asks the AI nothing when the policy is off or the organisation's AI is", () => {
    for (const policy of POLICIES) {
      const state: DeskState = { ...DESK_START, policy };
      if (!asksAi(policy)) {
        expect(rowsOf(state).every((row) => !row.answered)).toBe(true);
        expect(tallyOf(state).ai).toBe(0);
      }
      if (!policy.aiOn || policy.mode !== "decide") expect(tallyOf(state).ai).toBe(0);
    }
    const off = play(DECIDE, { type: "aiOn", on: false });
    expect(who(off)).toEqual([null, null, null]);
    expect(off.said).toBe(
      "AI is off for your organisation, so no policy runs: 3 pairs wait for a person.",
    );
    // The policy itself is untouched: switch AI back on and it applies again.
    expect(off.policy.mode).toBe("decide");
    expect(who(reduceDesk(off, { type: "aiOn", on: true }))).toEqual(["ai", null, null]);
  });

  it("recommends without deciding", () => {
    const state = play({ type: "mode", mode: "recommend" }, floor(FLOOR_RANGE.min));
    expect(who(state)).toEqual([null, null, null]);
    expect(rowsOf(state).every((row) => row.answered)).toBe(true);
    expect(outcomeOf(state, "meridian")).toEqual({ by: null, why: "recommend" });
  });

  it("undoes a decision for good: the pair goes back to a person, at any floor", () => {
    const decided = play(DECIDE);
    const undone = reduceDesk(decided, { type: "undo", pair: "meridian" });
    expect(outcomeOf(undone, "meridian")).toEqual({ by: null, why: "undone" });
    expect(undone.said).toBe(
      "You undid the AI's decision on Meridian Supply. The pair is back with a person, and the AI will not decide it again.",
    );
    // Lowering the floor, or turning the policy off and on again, never re-decides it.
    const later = [floor(FLOOR_RANGE.min), { type: "mode", mode: "off" } as const, DECIDE].reduce(
      reduceDesk,
      undone,
    );
    expect(outcomeOf(later, "meridian").by).toBeNull();
    expect(outcomeOf(later, "wrenfield").by).toBe("ai");
    // The person can then make the call; only an AI decision can be undone.
    const mine = reduceDesk(later, { type: "decide", pair: "meridian", call: "merge" });
    expect(outcomeOf(mine, "meridian")).toEqual({ by: "you", call: "merge" });
    expect(reduceDesk(mine, { type: "undo", pair: "meridian" })).toBe(mine);
    expect(reduceDesk(decided, { type: "undo", pair: "fennick" })).toBe(decided);
  });

  it("lets a person decide only what is waiting, and their call stands under any policy", () => {
    const decided = play(DECIDE);
    // The AI already decided Meridian: a person's press there changes nothing.
    expect(reduceDesk(decided, { type: "decide", pair: "meridian", call: "apart" })).toBe(decided);
    const mine = play({ type: "decide", pair: "wrenfield", call: "merge" }, DECIDE, floor(50));
    expect(outcomeOf(mine, "wrenfield")).toEqual({ by: "you", call: "merge" });
    expect(tallyOf(mine)).toEqual({ ai: 1, you: 1, waiting: 1 });
    const back = reduceDesk(mine, { type: "takeBack", pair: "wrenfield" });
    expect(outcomeOf(back, "wrenfield").by).toBe("ai");
    expect(back.said).toBe("You took back your call on Wrenfield. The pair is open again.");
  });

  it("goes back to the default, and keeps a repeated choice a no-op", () => {
    const busy = play(DECIDE, floor(70), { type: "undo", pair: "meridian" });
    const reset = reduceDesk(busy, { type: "reset" });
    expect(reset.policy).toEqual(DEFAULT_POLICY);
    expect(reset.calls).toEqual([]);
    expect(reset.undone).toEqual([]);
    expect(reset.said).toBe(DESK_START.said);
    expect(reduceDesk(DESK_START, { type: "mode", mode: "off" })).toBe(DESK_START);
    expect(reduceDesk(DESK_START, floor(DEFAULT_FLOOR))).toBe(DESK_START);
    // The floor stays on the slider's scale.
    expect(play(floor(10)).policy.floor).toBe(FLOOR_RANGE.min);
    expect(play(floor(100)).policy.floor).toBe(FLOOR_RANGE.max);
  });

  it("says the AI decided only where it did, and credits every decision", () => {
    for (const state of everyState()) {
      for (const row of rowsOf(state)) {
        const label = outcomeLabel(row.outcome, state.policy.floor);
        if (row.outcome.by === "ai") {
          expect(label).toMatch(/^Decided by AI: (same entity|different entities)$/);
        } else {
          expect(label, label).not.toMatch(AI_ACTS);
        }
      }
    }
    // Every sentence the status line says: only a decide policy, with AI on,
    // may have the AI deciding.
    for (const policy of POLICIES) {
      const flipped: DeskState = { ...DESK_START, policy: { ...policy, aiOn: !policy.aiOn } };
      const { said } = reduceDesk(flipped, { type: "aiOn", on: policy.aiOn });
      if (policy.mode === "decide" && policy.aiOn) expect(said).toMatch(/AI decides \d pairs?/);
      else expect(said).not.toMatch(AI_ACTS);
    }
    // Nor does a row the AI was never asked about.
    for (const policy of POLICIES) expect(unaskedReason(policy)).not.toMatch(AI_ACTS);
    expect(unaskedReason({ ...DEFAULT_POLICY, aiOn: false })).toContain("AI is off");
    // The answers themselves never claim to have acted.
    for (const pair of GREY_PAIRS) {
      expect(answerHeadline(pair)).not.toMatch(AI_ACTS);
      expect(pair.ai.reason).not.toMatch(AI_ACTS);
    }
    // The detector notices what it is for.
    expect("merged by AI").toMatch(AI_ACTS);
  });

  it("reserves room for every label a row can carry and the longest status lines", () => {
    for (const state of everyState()) {
      for (const row of rowsOf(state)) {
        // The ghosts print the floor at its widest, two digits like any other.
        expect(outcomeLabels(row.pair)).toContain(outcomeLabel(row.outcome, FLOOR_RANGE.max));
        const label = outcomeLabel(row.outcome, state.policy.floor);
        const longest = Math.max(...outcomeLabels(row.pair).map((ghost) => ghost.length));
        expect(label.length).toBeLessThanOrEqual(longest);
      }
    }
    const ghosts = longestStatuses();
    const longest = Math.max(...ghosts.map((ghost) => ghost.length));
    const walk: DeskAction[] = [
      DECIDE,
      floor(50),
      { type: "undo", pair: "wrenfield" },
      { type: "decide", pair: "fennick", call: "apart" },
      { type: "takeBack", pair: "fennick" },
      { type: "aiOn", on: false },
      { type: "mode", mode: "recommend" },
      { type: "reset" },
    ];
    for (let i = 1; i <= walk.length; i += 1) {
      expect(play(...walk.slice(0, i)).said.length).toBeLessThanOrEqual(longest);
    }
  });

  it("prints the policy as the dataset config holds it, marking what moved", () => {
    const text = (policy: Policy) => configLines(policy).map((line) => line.text);
    expect(text(DEFAULT_POLICY)).toEqual([
      "entity_type: account",
      "…",
      "review:",
      "  ai:",
      "    mode: off",
      "    min_confidence: 0.9",
      "    max_decisions_per_run: 200",
    ]);
    const changed = configLines({ mode: "decide", floor: 85, aiOn: true })
      .filter((line) => line.changed)
      .map((line) => line.text);
    expect(changed).toEqual(["    mode: decide", "    min_confidence: 0.85"]);
    // The panel keeps its shape whatever the policy.
    for (const policy of POLICIES) expect(configLines(policy)).toHaveLength(7);
    expect(switchBody(DEFAULT_POLICY)).toEqual({
      text: '{ "enabled": true }',
      changed: false,
      elided: false,
    });
    expect(switchBody({ ...DEFAULT_POLICY, aiOn: false }).text).toBe('{ "enabled": false }');
  });

  it("calls only operations the public API documents, with their methods", () => {
    for (const call of Object.values(POLICY_CALLS)) {
      const operation = doc.paths[call.operation];
      expect(operation, call.operation).toBeDefined();
      expect(Object.keys(operation ?? {}), call.operation).toContain(call.method.toLowerCase());
    }
  });
});
