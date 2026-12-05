/**
 * /features/review's policy desk as data: a dataset's review policy, the
 * organisation's AI switch, and what a run leaves in the review queue under
 * them. Pure, so the desk (review-policy.tsx) only draws it, and a unit test
 * holds every outcome to the product.
 *
 * Each rule is the product's (#1613):
 * - **The policy is the dataset config's `review.ai` block** (`er-config`
 *   `AiReviewPolicy`): `mode` is `off`, `recommend` or `decide`;
 *   `min_confidence` defaults to 0.9 and `max_decisions_per_run` to 200. Off
 *   is the default, and what every config without the block means.
 * - **The organisation's switch outranks it** (er-server `org_ai_settings`):
 *   with AI off for the organisation no review runs, whatever the policy says.
 * - **What the policy does with an answer is er-server's `disposition`**
 *   (`ai_review.rs`): only `decide`, with AI on, resolves a pair, and only a
 *   `match` or `no_match` at or above `min_confidence`. "Not sure" (`skip`)
 *   is an answer, never a decision. Every pair not decided stays in the queue
 *   for a person, with the answer attached.
 * - **A decision is a steward's action under the AI's name** (`ai:<model>`):
 *   the app shows it as "Decided by AI", in its words "same entity" or
 *   "different entities", with the confidence and reasons and an Undo
 *   (`components/review/ai-decisions.tsx`). Undo puts the pair back for a
 *   person, and the AI never decides that pair again.
 * - **It runs after a run.** The queue on the desk is the one a run leaves
 *   under the policy on screen.
 *
 * The queue is the home audit's (audit-model.ts `GREY_PAIRS`): the same three
 * pairs with the same illustrative answers, so the two pages cannot disagree.
 */
import { GREY_PAIRS, percent, type Call, type GreyPair, type PairId } from "./audit-model";

export type PolicyMode = "off" | "recommend" | "decide";

export type Policy = {
  mode: PolicyMode;
  /** `min_confidence` in whole percent, so the slider and the YAML agree exactly. */
  floor: number;
  /** The organisation's AI switch. */
  aiOn: boolean;
};

/** `er-config` `DEFAULT_AI_MIN_CONFIDENCE`, in percent. */
export const DEFAULT_FLOOR = 90;
/** `er-config` `DEFAULT_AI_MAX_DECISIONS_PER_RUN`. */
export const MAX_DECISIONS_PER_RUN = 200;
/** The floor's slider. The product takes 0 to 1; below a coin toss is not a policy to show. */
export const FLOOR_RANGE = { min: 50, max: 99 } as const;

export const DEFAULT_POLICY: Policy = { mode: "off", floor: DEFAULT_FLOOR, aiOn: true };

/** The three positions, in the product's tokens and the page's words. */
export const MODES: readonly { key: PolicyMode; label: string; says: string }[] = [
  {
    key: "off",
    label: "Off",
    says: "The default. No AI looks at this queue, and every pair waits for a person.",
  },
  {
    key: "recommend",
    label: "Recommend",
    says: "After each run, AI answers every pair with its reasons. A person decides each one.",
  },
  {
    key: "decide",
    label: "Decide",
    says: "After each run, AI decides the pairs it is sure enough about. The rest wait for a person, with its answer.",
  },
];

export function modeOf(key: PolicyMode): (typeof MODES)[number] {
  const mode = MODES.find((candidate) => candidate.key === key);
  if (!mode) throw new Error(`no mode ${key}`);
  return mode;
}

/** A decision in the app's words (`ai-decisions.tsx` `RESOLVED`). */
export const RESOLUTION: Record<Call, string> = {
  merge: "same entity",
  apart: "different entities",
};

/** The person's two calls, as the queue's buttons name them. */
export const CALL_BUTTON: Record<Call, string> = { merge: "Merge", apart: "Keep separate" };

/** Why a pair is still waiting for a person. */
export type Waiting = "off" | "ai-off" | "recommend" | "below" | "unsure" | "undone";

export type Outcome =
  { by: "ai"; call: Call } | { by: "you"; call: Call } | { by: null; why: Waiting };

export type Row = {
  pair: GreyPair;
  /** The AI's answer, when the run asked for one. */
  answered: boolean;
  outcome: Outcome;
};

export type DeskState = {
  policy: Policy;
  /** The person's calls, in the order made. */
  calls: readonly { pair: PairId; call: Call }[];
  /** Pairs whose AI decision a person undid. The AI never decides them again. */
  undone: readonly PairId[];
  /** The last change, in words: the desk's status line. */
  said: string;
};

export type DeskAction =
  | { type: "mode"; mode: PolicyMode }
  | { type: "floor"; floor: number }
  | { type: "aiOn"; on: boolean }
  | { type: "undo"; pair: PairId }
  | { type: "decide"; pair: PairId; call: Call }
  | { type: "takeBack"; pair: PairId }
  | { type: "reset" };

/** Whether a run under this policy asks the AI anything at all. */
export function asksAi(policy: Policy): boolean {
  return policy.aiOn && policy.mode !== "off";
}

/**
 * er-server's `disposition`: whether the policy resolves a pair on this
 * answer. Only `decide`, with AI on, at or above the floor, and never "not
 * sure".
 */
export function resolves(policy: Policy, pair: GreyPair): boolean {
  if (!policy.aiOn || policy.mode !== "decide") return false;
  if (pair.ai.verdict === "unsure") return false;
  return Math.round(pair.ai.confidence * 100) >= policy.floor;
}

function waitingWhy(state: DeskState, pair: GreyPair): Waiting {
  const { policy } = state;
  if (!policy.aiOn) return "ai-off";
  if (policy.mode === "off") return "off";
  if (policy.mode === "recommend") return "recommend";
  if (state.undone.includes(pair.id)) return "undone";
  return pair.ai.verdict === "unsure" ? "unsure" : "below";
}

/** The queue a run leaves under the desk's policy, in queue order. */
export function rowsOf(state: DeskState): Row[] {
  return GREY_PAIRS.map((pair) => {
    const answered = asksAi(state.policy);
    // A person's call stands: the AI only ever sees open pairs.
    const mine = state.calls.find((made) => made.pair === pair.id);
    if (mine) return { pair, answered, outcome: { by: "you", call: mine.call } };
    if (resolves(state.policy, pair) && !state.undone.includes(pair.id)) {
      return { pair, answered, outcome: { by: "ai", call: pair.ai.verdict as Call } };
    }
    return { pair, answered, outcome: { by: null, why: waitingWhy(state, pair) } };
  });
}

export type Tally = { ai: number; you: number; waiting: number };

export function tallyOf(state: DeskState): Tally {
  const rows = rowsOf(state);
  const count = (by: Outcome["by"]) => rows.filter((row) => row.outcome.by === by).length;
  return { ai: count("ai"), you: count("you"), waiting: count(null) };
}

/** What the AI said about a pair, in one line before its reasons. */
export function answerHeadline(pair: GreyPair): string {
  if (pair.ai.verdict === "unsure") return "AI: not sure";
  return `AI: ${RESOLUTION[pair.ai.verdict]} · ${percent(pair.ai.confidence)} sure`;
}

/** Why a row carries no AI answer: nobody asked the AI about it. */
export function unaskedReason(policy: Policy): string {
  return policy.aiOn
    ? "The policy is off, so the AI was not asked about this pair."
    : "AI is off for your organisation, so it was not asked.";
}

/** The label on a row's outcome, in the app's words. */
export function outcomeLabel(outcome: Outcome, floor: number): string {
  if (outcome.by === "ai") return `Decided by AI: ${RESOLUTION[outcome.call]}`;
  if (outcome.by === "you")
    return outcome.call === "merge" ? "You merged the pair" : "You kept them separate";
  switch (outcome.why) {
    case "off":
    case "ai-off":
      return "Waiting for a person";
    case "recommend":
      return "Waiting for a person, with the AI's answer";
    case "below":
      return `Left for a person: under your ${String(floor)}%`;
    case "unsure":
      return "Left for a person: the AI is not sure";
    case "undone":
      return "Undone: back with a person for good";
  }
}

/**
 * Every label a row can carry, so its slot reserves the longest and the desk
 * never changes height as the policy moves.
 */
export function outcomeLabels(pair: GreyPair): string[] {
  const calls: Call[] = ["merge", "apart"];
  const waiting: Waiting[] = ["off", "ai-off", "recommend", "below", "unsure", "undone"];
  const labels = [
    ...(pair.ai.verdict === "unsure"
      ? []
      : [outcomeLabel({ by: "ai", call: pair.ai.verdict }, DEFAULT_FLOOR)]),
    ...calls.map((call) => outcomeLabel({ by: "you", call }, DEFAULT_FLOOR)),
    ...waiting.map((why) => outcomeLabel({ by: null, why }, FLOOR_RANGE.max)),
  ];
  return [...new Set(labels)];
}

const plural = (count: number, one: string, many: string) =>
  `${String(count)} ${count === 1 ? one : many}`;

/** The policy in a sentence, then what a run leaves under it. */
function policySentence(state: DeskState): string {
  const { policy } = state;
  const { ai, waiting } = tallyOf(state);
  const left = plural(waiting, "pair waits", "pairs wait");
  if (!policy.aiOn)
    return `AI is off for your organisation, so no policy runs: ${left} for a person.`;
  if (policy.mode === "off")
    return `Off, the default: no AI looks at the queue, and ${left} for a person.`;
  if (policy.mode === "recommend")
    return `Recommend: after a run, AI answers each pair with its reasons, and ${left} for a person to decide.`;
  return `Decide at ${String(policy.floor)}% sure or more: after a run, AI decides ${plural(ai, "pair", "pairs")}, and ${left} for a person with its answer.`;
}

function pairName(id: PairId): string {
  const pair = GREY_PAIRS.find((candidate) => candidate.id === id);
  if (!pair) throw new Error(`unknown pair ${id}`);
  return pair.name;
}

/** What the status line says after an action. */
function sayAfter(action: DeskAction, next: DeskState): string {
  switch (action.type) {
    case "mode":
    case "floor":
    case "aiOn":
    case "reset":
      return policySentence(next);
    case "undo":
      return `You undid the AI's decision on ${pairName(action.pair)}. The pair is back with a person, and the AI will not decide it again.`;
    case "decide":
      return action.call === "merge"
        ? `You merged ${pairName(action.pair)}. An always-match rule now holds for the pair.`
        : `You kept ${pairName(action.pair)} separate. A never-match rule now holds for the pair.`;
    case "takeBack":
      return `You took back your call on ${pairName(action.pair)}. The pair is open again.`;
  }
}

const BLANK: Omit<DeskState, "said"> = { policy: DEFAULT_POLICY, calls: [], undone: [] };

export const DESK_START: DeskState = {
  ...BLANK,
  said: policySentence({ ...BLANK, said: "" }),
};

export function reduceDesk(state: DeskState, action: DeskAction): DeskState {
  const next = apply(state, action);
  if (next === state) return state;
  return { ...next, said: sayAfter(action, next) };
}

function apply(state: DeskState, action: DeskAction): DeskState {
  const outcome = (id: PairId) => rowsOf(state).find((row) => row.pair.id === id)?.outcome;
  const { policy } = state;
  switch (action.type) {
    case "mode":
      return policy.mode === action.mode
        ? state
        : { ...state, policy: { ...policy, mode: action.mode } };
    case "floor": {
      const floor = Math.min(FLOOR_RANGE.max, Math.max(FLOOR_RANGE.min, Math.round(action.floor)));
      return floor === policy.floor ? state : { ...state, policy: { ...policy, floor } };
    }
    case "aiOn":
      return policy.aiOn === action.on
        ? state
        : { ...state, policy: { ...policy, aiOn: action.on } };
    case "undo":
      // Only a decision the AI made can be undone.
      return outcome(action.pair)?.by === "ai"
        ? { ...state, undone: [...state.undone, action.pair] }
        : state;
    case "decide":
      // A person decides a pair still waiting for one.
      return outcome(action.pair)?.by === null
        ? { ...state, calls: [...state.calls, { pair: action.pair, call: action.call }] }
        : state;
    case "takeBack":
      return outcome(action.pair)?.by === "you"
        ? { ...state, calls: state.calls.filter((made) => made.pair !== action.pair) }
        : state;
    case "reset":
      return { ...BLANK, said: state.said };
  }
}

/**
 * The longest sentences the status line can say, so it reserves their height
 * and the page under the desk never moves as the visitor works it.
 */
export function longestStatuses(count = 3): string[] {
  const said = new Set<string>([DESK_START.said]);
  const floors = [FLOOR_RANGE.min, DEFAULT_FLOOR, FLOOR_RANGE.max];
  for (const mode of MODES.map((m) => m.key)) {
    for (const floor of floors) {
      for (const aiOn of [true, false]) {
        const base: DeskState = { ...DESK_START, policy: { mode, floor, aiOn } };
        said.add(policySentence(base));
        for (const pair of GREY_PAIRS) {
          for (const call of ["merge", "apart"] as const) {
            said.add(sayAfter({ type: "decide", pair: pair.id, call }, base));
          }
          said.add(sayAfter({ type: "undo", pair: pair.id }, base));
          said.add(sayAfter({ type: "takeBack", pair: pair.id }, base));
        }
      }
    }
  }
  return [...said].sort((a, b) => b.length - a.length).slice(0, count);
}

/** The operations the API panel prints, as `openapi.public.json` names them. */
export const POLICY_CALLS = {
  draft: { method: "POST", operation: "/v1/orgs/{org}/datasets/{ds}/config/versions" },
  publish: {
    method: "POST",
    operation: "/v1/orgs/{org}/datasets/{ds}/config/versions/{version}/publish",
  },
  aiSettings: { method: "PUT", operation: "/v1/orgs/{org}/ai-settings" },
} as const;

export type ConfigLine = { text: string; changed: boolean; elided: boolean };

/** `min_confidence` as the YAML prints it: 0.9, 0.85. */
export function confidenceText(floor: number): string {
  return String(floor / 100);
}

/**
 * The policy as the dataset config holds it: the `review.ai` block, with
 * everything the desk does not touch elided as `…`, because a config version
 * is the whole document. A line that differs from the product's default is
 * marked changed. The block is written whole even when it is the default, so
 * the panel keeps its shape.
 */
export function configLines(policy: Policy): ConfigLine[] {
  const line = (text: string, changed = false, elided = false): ConfigLine => ({
    text,
    changed,
    elided,
  });
  return [
    line("entity_type: account"),
    line("…", false, true),
    line("review:"),
    line("  ai:"),
    line(`    mode: ${policy.mode}`, policy.mode !== DEFAULT_POLICY.mode),
    line(`    min_confidence: ${confidenceText(policy.floor)}`, policy.floor !== DEFAULT_FLOOR),
    line(`    max_decisions_per_run: ${String(MAX_DECISIONS_PER_RUN)}`),
  ];
}

/** The organisation's switch, as the AI settings call takes it. */
export function switchBody(policy: Policy): ConfigLine {
  return {
    text: `{ "enabled": ${String(policy.aiOn)} }`,
    changed: policy.aiOn !== DEFAULT_POLICY.aiOn,
    elided: false,
  };
}
