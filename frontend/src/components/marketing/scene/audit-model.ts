/**
 * The home audit's story as data: what the visitor decides, and everything
 * that follows from it. Pure, so the film (audit-desk.tsx) only times and
 * draws it, and a unit test holds every claim the film makes to the product.
 *
 * Each step is one the product verifiably takes:
 * - **A review decision becomes a rule.** "Merge" leaves an always-match rule
 *   on the pair, and "Keep separate" a never-match rule (the steward drain in
 *   er-cli, `resolve_review`; the queue resolves one pair at a time or in bulk).
 * - **AI decides only within the dataset's policy** (#1613). "Let AI decide"
 *   is a dataset's `review.ai.mode: decide` at a floor the film shows: the
 *   model answers each pair (match, no match, or not sure) with its
 *   confidence and reason, and only a match or no-match at or above the floor
 *   is resolved (er-server `ai_review.rs` `disposition`). That decision is the
 *   same rule a person's call writes, credited to the AI ("Decided by AI"), and
 *   an Undo puts the pair back with the person for good
 *   (`components/review/ai-decisions.tsx`). "Not sure" is never a decision.
 *   Off ("You decide") is the default, and nothing is decided by AI without
 *   the visitor turning it on: time alone writes nothing.
 * - **A call can be taken back.** A rule can be deleted
 *   (`assertions/[assertionId]`), and the pair goes back to review.
 * - **Unmerge writes one never-match rule per record split off**, against a
 *   record that stays (er-server `unmerge_entity`). The split then lands with
 *   the reconcile job, in the app's own words.
 * - **The rules outlast the score.** A correction changes the grouping and
 *   does not retrain the model, so the next run scores the pairs the same and
 *   the rules decide.
 */
import {
  MERIDIAN_APART_ENTITY,
  MERIDIAN_ENTITY,
  MERIDIAN_LTD,
  MERIDIAN_LTD_ENTITY,
  MERIDIAN_NAME,
  MERIDIAN_PAIRS,
  MERIDIAN_SOURCES,
  MERIDIAN_THRESHOLDS,
} from "./meridian";
import { formatProbability, matchProbability } from "./score";

/**
 * The film's moments, in order. Two of them wait for the visitor (`call` and
 * `audit`); the rest play for a set time and move on.
 */
export type AuditScene = "zone" | "call" | "called" | "audit" | "unmerged" | "holds";
/** The two calls that can be made on a pair in the review band. */
export type Call = "merge" | "apart";
/** The dataset's review policy: off (the person decides) or AI deciding within it. */
export type Mode = "you" | "ai";
export type PairId = "meridian" | "wrenfield" | "fennick";

/**
 * One call made on a pair: by the AI, within the policy, or by the person.
 * For a person's call, `ai` says what the AI had done with the pair: left it
 * to them (not sure, or under the floor), had its decision undone by them, or
 * nothing (AI off).
 */
export type Made =
  | { pair: PairId; call: Call; by: "ai" }
  | { pair: PairId; call: Call; by: "you"; ai: "left" | "undone" | null };
/** A person's call, as the state keeps it. */
export type MadeByYou = Extract<Made, { by: "you" }>;

export type AuditState = {
  scene: AuditScene;
  mode: Mode;
  /** The person's calls on the review queue, in the order they were made. */
  calls: readonly MadeByYou[];
  /** Pairs whose AI decision the person undid: the AI never decides them again. */
  undone: readonly PairId[];
  /** Whether Meridian Supply Ltd's row is selected on E-1042's record view. */
  ticked: boolean;
};

export type AuditAction =
  | { type: "advance" }
  | { type: "mode"; mode: Mode }
  | { type: "decide"; pair: PairId; call: Call }
  | { type: "undo"; pair: PairId }
  | { type: "takeBack"; pair: PairId }
  | { type: "tick"; ticked: boolean }
  | { type: "unmerge" }
  | { type: "jump"; step: number }
  | { type: "scrub"; moment: number; from: number; touched: boolean };

/** The step rail: four steps over the six moments. */
export const AUDIT_STEPS = [
  { label: "The gray zone", short: "Gray zone" },
  { label: "Your calls", short: "Your calls" },
  { label: "Unmerge", short: "Unmerge" },
  { label: "It holds", short: "It holds" },
] as const;

const STEP_OF: Record<AuditScene, number> = {
  zone: 0,
  call: 1,
  called: 1,
  audit: 2,
  unmerged: 2,
  holds: 3,
};

export function stepOf(scene: AuditScene): number {
  return STEP_OF[scene];
}

/** The switch's two positions: the policy off, or AI deciding within it. */
export const MODE_LABEL: Record<Mode, string> = { you: "You decide", ai: "Let AI decide" };
export const CALL_LABEL: Record<Call, string> = { merge: "Merge", apart: "Keep separate" };

const probability = (pair: readonly { weight: number }[]) =>
  matchProbability(pair.map((comparison) => comparison.weight));

/** Salesforce ↔ API: inside the review band, so a person decides. */
export const CLOSE_PROBABILITY = probability(MERIDIAN_PAIRS.close);
/** Salesforce ↔ Meridian Supply Ltd: above auto-join, so it joined alone. */
export const WRONG_PROBABILITY = probability(MERIDIAN_PAIRS.wrong);
export const CLOSE_SCORE = formatProbability(CLOSE_PROBABILITY);
export const WRONG_SCORE = formatProbability(WRONG_PROBABILITY);

const [SALESFORCE, CSV, API] = MERIDIAN_SOURCES;

/** How the film names each record: its source, then its name. */
export const RECORD = {
  salesforce: {
    source: SALESFORCE.label,
    name: SALESFORCE.raw.name,
    address: SALESFORCE.raw.address,
  },
  csv: { source: CSV.label, name: CSV.raw.name, address: CSV.raw.address },
  api: { source: API.label, name: API.raw.name, address: API.raw.address },
  ltd: {
    source: MERIDIAN_LTD.label,
    name: MERIDIAN_LTD.raw.name,
    address: MERIDIAN_LTD.raw.address,
  },
} as const;
export type RecordKey = keyof typeof RECORD;

/** How a rule names its records: by source, except the one that came in later. */
export const RULE_LABEL: Record<RecordKey, string> = {
  salesforce: SALESFORCE.label,
  csv: CSV.label,
  api: API.label,
  ltd: MERIDIAN_LTD.raw.name,
};

/** The model's answer on one pair, as `er-ai`'s adjudicator shapes it. */
export type AiAnswer = {
  verdict: Call | "unsure";
  /** The model's own confidence, 0–1. Distinct from the matcher's score. */
  confidence: number;
  /** The one line shown beside the verdict. */
  reason: string;
  /** The reason cut to a clause, for the history line a decision leaves. */
  brief: string;
};

export type ReviewRecord = { source: string; name: string; detail: string; entity: string };

export type GreyPair = {
  id: PairId;
  /** The company the pair is about, as a rule and the history name it. */
  name: string;
  /** Which two records: the second half of the rule's label. */
  link: string;
  /** The matcher's probability, and as printed. */
  p: number;
  score: string;
  records: readonly [ReviewRecord, ReviewRecord];
  /** What agreed and what did not, in one line. */
  evidence: string;
  /** An illustrative answer, as the product's adjudicator returns one. */
  ai: AiAnswer;
  /** The call the poster and "Play it for me" make. */
  usual: Call;
};

/**
 * The review queue: the three pairs the first step drops in the band, one of
 * them Meridian's. Fictional, like every record on the site, and they carry
 * no contact details. The answers cover the three the product's adjudicator
 * can give: one confident merge, one confident "keep separate", and one it is
 * not sure about, which stays with the person.
 */
export const GREY_PAIRS: readonly GreyPair[] = [
  {
    id: "meridian",
    name: MERIDIAN_NAME,
    link: "Salesforce ↔ API",
    p: CLOSE_PROBABILITY,
    score: CLOSE_SCORE,
    records: [
      {
        source: SALESFORCE.label,
        name: SALESFORCE.raw.name,
        detail: SALESFORCE.raw.address,
        entity: MERIDIAN_ENTITY,
      },
      {
        source: API.label,
        name: API.raw.name,
        detail: API.raw.address,
        entity: MERIDIAN_APART_ENTITY,
      },
    ],
    evidence: "The name and street agree once cleaned; the phone differs.",
    ai: {
      verdict: "merge",
      confidence: 0.91,
      reason: "Same company: the name and street agree, and a second line explains the phone.",
      brief: "the name and street agree",
    },
    usual: "merge",
  },
  {
    id: "wrenfield",
    name: "Wrenfield",
    link: "Pediatrics ↔ Dental",
    p: 0.88,
    score: formatProbability(0.88),
    records: [
      {
        source: "Salesforce",
        name: "Wrenfield Pediatrics",
        detail: "400 Alder Ave, Suite 2",
        entity: "E-1187",
      },
      {
        source: "CSV upload",
        name: "Wrenfield Family Dental",
        detail: "400 Alder Ave, Suite 5",
        entity: "E-1190",
      },
    ],
    evidence: "The street and the front-desk phone agree; the names only partly do.",
    ai: {
      verdict: "apart",
      confidence: 0.87,
      reason: "Two practices in one building: they share a front desk, not a business.",
      brief: "two practices in one building",
    },
    usual: "apart",
  },
  {
    id: "fennick",
    name: "Fennick & Rowe",
    link: "Portland ↔ Seattle",
    p: 0.84,
    score: formatProbability(0.84),
    records: [
      {
        source: "CSV upload",
        name: "Fennick & Rowe Interiors",
        detail: "Portland, OR",
        entity: "E-1312",
      },
      { source: "API", name: "Fennick & Rowe", detail: "Seattle, WA", entity: "E-1340" },
    ],
    evidence: "The name and the domain agree; the city differs.",
    ai: {
      verdict: "unsure",
      confidence: 0.55,
      reason: "One firm that moved, or two that share a name: nothing here settles it.",
      brief: "nothing here settles it",
    },
    usual: "apart",
  },
];

/** The records in the queue, and so the entities they start as. */
export const QUEUE_RECORDS = GREY_PAIRS.length * 2;

/**
 * The policy's floor (`review.ai.min_confidence`): at or above it, AI decides
 * a match or no-match. An illustrative setting, shown on screen; the
 * product's default is 0.9, and /features/review lets a visitor move it.
 */
export const AI_FLOOR = 0.85;

export function pairOf(id: PairId): GreyPair {
  const pair = GREY_PAIRS.find((candidate) => candidate.id === id);
  if (!pair) throw new Error(`unknown pair ${id}`);
  return pair;
}

/** Whether the policy lets AI decide this pair: never "not sure", never under the floor. */
export function isConfident(pair: GreyPair): boolean {
  return pair.ai.verdict !== "unsure" && pair.ai.confidence >= AI_FLOOR;
}

export function percent(confidence: number): string {
  return `${(confidence * 100).toFixed(0)}%`;
}

/**
 * The decisions the policy makes after the run: with AI deciding, every pair
 * the person has not called, whose answer clears the floor, and whose
 * decision the person has not undone. Derived, never stored, so turning the
 * policy off takes them away and turning it on is the only thing that makes
 * them.
 */
export function aiCalls(state: AuditState): Made[] {
  if (state.mode !== "ai") return [];
  return GREY_PAIRS.filter(
    (pair) =>
      isConfident(pair) &&
      !state.undone.includes(pair.id) &&
      !state.calls.some((made) => made.pair === pair.id),
  ).map((pair): Made => ({ pair: pair.id, call: pair.ai.verdict as Call, by: "ai" }));
}

/** Every call on the queue: the policy's after the run, then the person's in order. */
export function allCalls(state: AuditState): Made[] {
  return [...aiCalls(state), ...state.calls];
}

/** The call made on a pair, if one has been. */
export function callOn(state: AuditState, id: PairId): Made | undefined {
  return allCalls(state).find((made) => made.pair === id);
}

/** The pairs still waiting for a call, in queue order. The first is on top. */
export function pendingPairs(state: AuditState): GreyPair[] {
  return GREY_PAIRS.filter((pair) => !callOn(state, pair.id));
}

/** What the AI had done with a pair when the person called it. */
function stance(state: AuditState, pair: GreyPair): MadeByYou["ai"] {
  if (state.mode !== "ai") return null;
  return state.undone.includes(pair.id) ? "undone" : "left";
}

/** The entities the queue's records sit in: each merge makes two into one. */
export function entityCount(state: AuditState): number {
  return QUEUE_RECORDS - allCalls(state).filter((made) => made.call === "merge").length;
}

export const AUDIT_START: AuditState = {
  scene: "zone",
  mode: "you",
  calls: [],
  undone: [],
  ticked: false,
};

/**
 * The poster: the end of the usual path, which is "Play it for me": AI
 * deciding within the policy, so it decides the two pairs it is sure about;
 * the pair it is not sure about kept separate by the person; and the record
 * that joined by mistake unmerged. Reduced motion, the page without
 * JavaScript and the visual baseline all show it, because it tells the whole
 * story on its own: two corrected entities, the rules, who made each one, and
 * the history.
 */
export const AUDIT_POSTER: AuditState = {
  scene: "holds",
  mode: "ai",
  calls: [{ pair: "fennick", call: "apart", by: "you", ai: "left" }],
  undone: [],
  ticked: true,
};

/** Whether a moment waits for the visitor rather than playing on. */
export function waits(scene: AuditScene): boolean {
  return scene === "call" || scene === "audit";
}

const deciding = (scene: AuditScene) => scene === "call" || scene === "called";

/** The queue moves on once nothing is left in it. */
function settle(state: AuditState): AuditState {
  return { ...state, scene: pendingPairs(state).length === 0 ? "called" : "call" };
}

export function reduceAudit(state: AuditState, action: AuditAction): AuditState {
  switch (action.type) {
    case "advance":
      // Time moves the film between moments. It never makes a call: the
      // review queue's moment waits, whatever the mode.
      if (state.scene === "zone") return { ...state, scene: "call" };
      if (state.scene === "called") return { ...state, scene: "audit", ticked: false };
      if (state.scene === "unmerged") return { ...state, scene: "holds" };
      return state;
    case "mode":
      // The visitor sets the policy. Turning AI on is what lets it decide the
      // pairs it is sure about; turning it off hands them back.
      return deciding(state.scene) && state.mode !== action.mode
        ? settle({ ...state, mode: action.mode })
        : state;
    case "decide": {
      if (state.scene !== "call" || callOn(state, action.pair)) return state;
      const made: MadeByYou = {
        pair: action.pair,
        call: action.call,
        by: "you",
        ai: stance(state, pairOf(action.pair)),
      };
      return settle({ ...state, calls: [...state.calls, made] });
    }
    case "undo":
      // Only a decision the AI made can be undone, and it stays undone.
      if (!deciding(state.scene) || callOn(state, action.pair)?.by !== "ai") return state;
      return settle({ ...state, undone: [...state.undone, action.pair] });
    case "takeBack":
      if (!deciding(state.scene) || callOn(state, action.pair)?.by !== "you") return state;
      return settle({
        ...state,
        calls: state.calls.filter((made) => made.pair !== action.pair),
      });
    case "tick":
      return state.scene === "audit" ? { ...state, ticked: action.ticked } : state;
    case "unmerge":
      return state.scene === "audit" && state.ticked ? { ...state, scene: "unmerged" } : state;
    case "jump":
      return jumpTo(state, action.step);
    case "scrub":
      return scrubTo(state, action);
  }
}

/** The person's calls, plus the usual one on each pair still waiting. */
export function withUsualCalls(state: AuditState): readonly MadeByYou[] {
  const filled = pendingPairs(state).map((pair): MadeByYou => ({
    pair: pair.id,
    call: pair.usual,
    by: "you",
    ai: stance(state, pair),
  }));
  return [...state.calls, ...filled];
}

/** The start of a step. Jumping ahead fills in the calls it skipped. */
function jumpTo(state: AuditState, step: number): AuditState {
  if (step <= 0) return AUDIT_START;
  const { mode } = state;
  if (step === 1) return { scene: "call", mode, calls: [], undone: [], ticked: false };
  const calls = withUsualCalls(state);
  const { undone } = state;
  if (step === 2) return { scene: "audit", mode, calls, undone, ticked: false };
  return { scene: "holds", mode, calls, undone, ticked: true };
}

/**
 * The film's moments in scroll order: the usual path, one change at a time, so
 * scrolling shows everything a click would. Reached through the reducer
 * itself, so a moment can never be a state the controls could not make.
 */
export const AUDIT_MOMENTS: readonly AuditState[] = (
  [
    { type: "advance" },
    { type: "mode", mode: "ai" },
    { type: "decide", pair: "fennick", call: "apart" },
    { type: "advance" },
    { type: "tick", ticked: true },
    { type: "unmerge" },
    { type: "advance" },
  ] satisfies AuditAction[]
).reduce<AuditState[]>(
  (moments, action) => [...moments, reduceAudit(moments.at(-1) ?? AUDIT_START, action)],
  [AUDIT_START],
);
/** Each moment's share of the scroll: the ones with more to read get more of it. */
const MOMENT_SHARES = [1.1, 0.9, 1, 1, 1, 0.6, 0.9, 0.8] as const;
const SHARE_TOTAL = MOMENT_SHARES.reduce((sum, share) => sum + share, 0);

/** The moment at `progress` (0–1) of the pinned scroll. */
export function momentAt(progress: number): number {
  let edge = 0;
  for (const [index, share] of MOMENT_SHARES.entries()) {
    edge += share / SHARE_TOTAL;
    if (progress < edge) return index;
  }
  return MOMENT_SHARES.length - 1;
}

/** Where in the scroll a step begins to show: the middle of its first moment. */
export function progressOf(step: number): number {
  const first = AUDIT_MOMENTS.findIndex((moment) => stepOf(moment.scene) === step);
  const before = MOMENT_SHARES.slice(0, first).reduce<number>((sum, share) => sum + share, 0);
  return (before + (MOMENT_SHARES[first] ?? 0) / 2) / SHARE_TOTAL;
}

function momentOf(state: AuditState): number {
  switch (state.scene) {
    case "zone":
      return 0;
    case "call":
      return state.mode === "you" ? 1 : 2;
    case "called":
      return 3;
    case "audit":
      return state.ticked ? 5 : 4;
    case "unmerged":
      return 6;
    case "holds":
      return 7;
  }
}

/**
 * The state scrolling to a moment shows. Until the visitor touches a control
 * it is the usual path. After that their own calls are kept: scrolling moves
 * the film between steps around them, and never makes a call in their queue.
 */
function scrubTo(
  state: AuditState,
  { moment, from, touched }: { moment: number; from: number; touched: boolean },
): AuditState {
  if (!touched || moment === 0) return AUDIT_MOMENTS[moment] ?? state;
  // Already further along by their own hand: scrolling on does not undo it.
  if (moment > from && momentOf(state) >= moment) return state;
  if (moment <= 3) return deciding(state.scene) ? state : settle({ ...state, ticked: false });
  if (moment === 7) return jumpTo(state, 3);
  const joined = jumpTo(state, 2);
  if (moment === 4) return joined;
  const ticked: AuditState = { ...joined, ticked: true };
  return moment === 5 ? ticked : { ...ticked, scene: "unmerged" };
}

/** The call on Meridian's pair, which the record view and the next run follow. */
export function meridianCall(state: AuditState): Call | null {
  return callOn(state, "meridian")?.call ?? null;
}

/**
 * The run's candidate pairs, as the first step drops them on the scale.
 * Illustrative positions, not a statistic: most pairs land at the two ends,
 * and the queue's three wait in the review band.
 */
const SETTLED = [
  0.06, 0.12, 0.19, 0.27, 0.34, 0.41, 0.48, 0.56, 0.63, 0.71, 0.955, 0.962, 0.968, 0.974, 0.979,
  0.985, 0.99, 0.994, 0.998,
];
export const ZONE_PAIRS: readonly { p: number; meridian: boolean }[] = [
  ...SETTLED,
  ...GREY_PAIRS.map((pair) => pair.p),
]
  .sort((a, b) => a - b)
  .map((p) => ({ p, meridian: p === CLOSE_PROBABILITY }));

/** The share of the scale each zone takes: a drawing choice, never read as a rate. */
export const ZONE_WIDTHS = { separate: 0.46, review: 0.26 } as const;

/** A pair's place on the first step's scale, whose three zones get readable widths. */
export function zonePosition(p: number): number {
  const { review, autoJoin } = MERIDIAN_THRESHOLDS;
  if (p < review) return (p / review) * ZONE_WIDTHS.separate;
  if (p < autoJoin)
    return ZONE_WIDTHS.separate + ((p - review) / (autoJoin - review)) * ZONE_WIDTHS.review;
  return (
    ZONE_WIDTHS.separate +
    ZONE_WIDTHS.review +
    ((p - autoJoin) / (1 - autoJoin)) * (1 - ZONE_WIDTHS.separate - ZONE_WIDTHS.review)
  );
}

export type Entity = { id: string; name: string; members: readonly RecordKey[] };

/**
 * Meridian's entities at a moment. Salesforce and the CSV row joined on their
 * own; the API record waits in the review queue until the visitor's call, and
 * Meridian Supply Ltd joins a week later and leaves when it is unmerged.
 */
export function entitiesAt(state: AuditState): [Entity, ...Entity[]] {
  const split = state.scene === "unmerged" || state.scene === "holds";
  const call = meridianCall(state);
  const members: RecordKey[] = ["salesforce", "csv"];
  if (call === "merge") members.push("api");
  if (state.scene === "audit") members.push("ltd");
  const entities: [Entity, ...Entity[]] = [{ id: MERIDIAN_ENTITY, name: MERIDIAN_NAME, members }];
  if (call === "apart")
    entities.push({ id: MERIDIAN_APART_ENTITY, name: RECORD.api.name, members: ["api"] });
  if (split) entities.push({ id: MERIDIAN_LTD_ENTITY, name: RECORD.ltd.name, members: ["ltd"] });
  return entities;
}

export type Rule = { kind: "always" | "never"; a: RecordKey; b: RecordKey; why: string };

/** The rule a call writes: merge is always-match, keep separate is never-match. */
export function ruleKind(call: Call): Rule["kind"] {
  return call === "merge" ? "always" : "never";
}

/**
 * The rules on E-1042's record view. The unmerge writes exactly one: the
 * split-off record against the representative that stays, as
 * `unmerge_entity` does.
 */
export function rulesAt(state: AuditState): Rule[] {
  const rules: Rule[] = [];
  const made = callOn(state, "meridian");
  if (made)
    rules.push({
      kind: ruleKind(made.call),
      a: "salesforce",
      b: "api",
      why: made.by === "ai" ? "decided by AI" : "your review call",
    });
  if (state.scene === "unmerged" || state.scene === "holds") {
    rules.push({ kind: "never", a: "ltd", b: "salesforce", why: "your unmerge" });
  }
  return rules;
}

/** Who a call's rule is credited to, in the queue's rule list. */
export function creditFor(made: Made): string {
  if (made.by === "ai") return `Decided by AI · ${percent(pairOf(made.pair).ai.confidence)} sure`;
  if (made.ai === "left") return "Your call · AI left it to you";
  if (made.ai === "undone") return "Your call · AI's undone";
  return "Your call";
}

/** Who a call's history entry names. */
export function callWho(made: Made): string {
  return made.by === "ai" ? "AI" : "You";
}

/** The sentence a call leaves in the history, after its "AI" or "You". */
export function callEntry(made: Made): string {
  const pair = pairOf(made.pair);
  const action = made.call === "merge" ? `merged ${pair.name}` : `kept ${pair.name} separate`;
  const how =
    made.by === "ai"
      ? ` (${percent(pair.ai.confidence)} sure: ${pair.ai.brief})`
      : made.ai === "left"
        ? ", which AI left to you"
        : made.ai === "undone"
          ? ", after undoing the AI's decision"
          : "";
  const rule = made.call === "merge" ? "Always-match" : "Never-match";
  return `${action}${how}. ${rule} rule written.`;
}

export type HistoryEntry = { who: string; what: string };

/** The audit trail the film builds, oldest first: the policy's calls after the run, then the person's. */
export function historyAt(state: AuditState): HistoryEntry[] {
  const entries: HistoryEntry[] = allCalls(state).map((made) => ({
    who: callWho(made),
    what: callEntry(made),
  }));
  if (state.scene === "audit" || state.scene === "unmerged" || state.scene === "holds") {
    entries.push({
      who: "Import",
      what: `${RECORD.ltd.name} joined ${MERIDIAN_ENTITY} on its own at ${WRONG_SCORE}.`,
    });
  }
  if (state.scene === "unmerged" || state.scene === "holds") {
    entries.push({
      who: "You",
      what: `unmerged ${RECORD.ltd.name}. One never-match rule written.`,
    });
  }
  if (state.scene === "holds") {
    entries.push(
      { who: "Reconcile", what: `split it out as ${MERIDIAN_LTD_ENTITY}.` },
      { who: "Next run", what: "scored the pairs the same. Your rules held." },
    );
  }
  return entries;
}

/**
 * The longest the history gets, so its card can reserve that height: the
 * longest sentence each pair can leave, then everything after the queue.
 */
export function longestHistory(): HistoryEntry[] {
  const longest = GREY_PAIRS.map((pair) => {
    const options: Made[] = (["merge", "apart"] as const).flatMap((call) => [
      { pair: pair.id, call, by: "ai" as const },
      ...(["left", "undone", null] as const).map((ai): Made => ({
        pair: pair.id,
        call,
        by: "you",
        ai,
      })),
    ]);
    const sentences = options.map(callEntry);
    return sentences.reduce((a, b) => (b.length > a.length ? b : a));
  });
  return [
    ...longest.map((what) => ({ who: "You", what })),
    // Everything after the queue: no calls, and no policy to make any.
    ...historyAt({ ...AUDIT_POSTER, mode: "you", calls: [] }),
  ];
}

export type NextRunRow = { pair: string; score: string; outcome: string; kind: "always" | "never" };

/** The run after the correction: the scores are unchanged and the rules decide. */
export function nextRunAt(state: AuditState): NextRunRow[] {
  const closeKept = meridianCall(state) === "apart";
  return [
    {
      pair: `Salesforce ↔ ${RECORD.ltd.name}`,
      score: WRONG_SCORE,
      outcome: "Kept apart by your never-match rule",
      kind: "never",
    },
    {
      pair: "Salesforce ↔ API",
      score: CLOSE_SCORE,
      outcome: closeKept
        ? `Kept apart by your never-match rule, as ${MERIDIAN_APART_ENTITY}`
        : "Joined by your always-match rule",
      kind: closeKept ? "never" : "always",
    },
  ];
}

const { review, autoJoin } = MERIDIAN_THRESHOLDS;

/** The one-line explanation every score carries: explain, don't gate. */
export function explainScore(pair: GreyPair): string {
  return `${pair.score} sits in your review band, between ${review.toFixed(2)} and ${autoJoin.toFixed(2)}, so a person decides.`;
}

/** What the AI said about a pair, in one line before its reason. */
export function answerHeadline(pair: GreyPair, undone = false): string {
  if (pair.ai.verdict === "unsure")
    return `AI is not sure (${percent(pair.ai.confidence)}) · left for you`;
  const answer = `${CALL_LABEL[pair.ai.verdict]} · ${percent(pair.ai.confidence)} sure`;
  if (undone) return `You undid AI's ${answer}`;
  if (!isConfident(pair)) return `AI says ${answer} · under the floor, left for you`;
  return `AI decides: ${answer}`;
}

/** What the status line says at each moment, for sight and for screen readers. */
export function statusAt(state: AuditState): string {
  switch (state.scene) {
    case "zone":
      return "Most pairs decide themselves. The close ones wait in the gray zone between your two thresholds.";
    case "call": {
      const [top] = pendingPairs(state);
      if (!top) return clearStatus(state);
      if (state.mode === "you")
        return `Your call on ${top.name}. ${explainScore(top)} Merge the pair, or keep it separate.`;
      if (state.undone.includes(top.id))
        return `You undid the AI's decision on ${top.name}. It is back with you, and AI will not decide it again. Merge the pair, or keep it separate.`;
      const decided = aiCalls(state).length;
      const lead =
        decided === 0
          ? `AI decided no pairs at ${percent(AI_FLOOR)} sure or more.`
          : `AI decided ${decided === 1 ? "1 pair" : `${String(decided)} pairs`} at ${percent(AI_FLOOR)} sure or more, each marked as its own and undoable.`;
      const why =
        top.ai.verdict === "unsure"
          ? `It is not sure about ${top.name} (${percent(top.ai.confidence)}), so that call is yours.`
          : `${top.name} is under the floor, so that call is yours.`;
      return `${lead} ${why}`;
    }
    case "called":
      return clearStatus(state);
    case "audit":
      return state.ticked
        ? `${RECORD.ltd.name} is selected. Unmerge it to split it out.`
        : `A week later, ${RECORD.ltd.name} joined on its own at ${WRONG_SCORE}. It is a different company, in London: select it, then unmerge.`;
    case "unmerged":
      return "Unmerge applied. One never-match rule is written, and the split lands with the reconcile job.";
    case "holds":
      return "The next run scores the pairs the same, and your rules hold. Every call is in the history.";
  }
}

function clearStatus(state: AuditState): string {
  const count = entityCount(state);
  const byAi = aiCalls(state).length;
  const written = `${String(allCalls(state).length)} rules written${byAi > 0 ? ` (${String(byAi)} by AI)` : ""}`;
  const back =
    byAi > 0 ? "Any call can be taken back or undone." : "Any call can still be taken back.";
  return `Queue clear: ${written}, and these ${String(QUEUE_RECORDS)} records are now ${String(count)} entities. ${back}`;
}

/**
 * Every sentence the status line can say. The line reserves the height of the
 * longest, so the page under the film never moves as it changes.
 */
export function allStatuses(): string[] {
  const states: AuditState[] = [AUDIT_START];
  // The queue in every reachable shape: each mode, each set of undone AI
  // decisions, and each pair called by the person either way or not at all.
  const choices = [null, "merge", "apart"] as const;
  const undoable = GREY_PAIRS.filter(isConfident).map((pair) => pair.id);
  const undoneSets = undoable.reduce<PairId[][]>(
    (sets, id) => [...sets, ...sets.map((set) => [...set, id])],
    [[]],
  );
  for (const mode of ["you", "ai"] as const) {
    for (const undone of undoneSets) {
      for (let code = 0; code < choices.length ** GREY_PAIRS.length; code += 1) {
        const calls: MadeByYou[] = [];
        GREY_PAIRS.forEach((pair, index) => {
          const call = choices[Math.floor(code / choices.length ** index) % choices.length];
          if (!call) return;
          const ai = mode === "ai" ? (undone.includes(pair.id) ? "undone" : "left") : null;
          calls.push({ pair: pair.id, call, by: "you", ai });
        });
        const base: AuditState = { scene: "call", mode, calls, undone, ticked: false };
        states.push(settle(base));
      }
    }
  }
  const done = withUsualCalls(AUDIT_START);
  const after = { mode: "you", calls: done, undone: [] } as const;
  states.push(
    { scene: "audit", ...after, ticked: false },
    { scene: "audit", ...after, ticked: true },
    { scene: "unmerged", ...after, ticked: true },
    AUDIT_POSTER,
  );
  return [...new Set(states.map(statusAt))];
}
