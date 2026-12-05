/**
 * The home audit's story as data: what the visitor decides, and everything
 * that follows from it. Pure, so the film (audit-desk.tsx) only times and
 * draws it, and a unit test holds every claim the film makes to the product.
 *
 * Each step is one the product verifiably takes:
 * - **A review decision becomes a rule.** "Merge" leaves an always-match rule
 *   on the pair, and "Keep separate" a never-match rule (the steward drain in
 *   er-cli, `resolve_review`; the queue resolves one pair at a time or in bulk).
 * - **AI recommends; a person decides.** With AI on, each pair can carry a
 *   recommendation with the model's confidence and its reason
 *   (`src/lib/adjudicate/propose.ts`: match, no match, or not sure). Nothing is
 *   written until the person accepts or overrides it. "AI decides within your
 *   policy" is #1613 and is not claimed here.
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
/** The two calls a person can make on a pair in the review band. */
export type Call = "merge" | "apart";
/** Who makes the call: the person alone, or the person with AI recommendations. */
export type Mode = "you" | "ai";
export type PairId = "meridian" | "wrenfield" | "fennick";

/**
 * One call made on a pair, always by the person. `ai` says how it relates to
 * the recommendation on screen when it was made: accepted, overridden, or none
 * (AI off, or not sure enough to recommend).
 */
export type Made = { pair: PairId; call: Call; ai: "accepted" | "overridden" | null };

export type AuditState = {
  scene: AuditScene;
  mode: Mode;
  /** The calls made on the review queue, in the order they were made. */
  calls: readonly Made[];
  /** Whether Meridian Supply Ltd's row is selected on E-1042's record view. */
  ticked: boolean;
};

export type AuditAction =
  | { type: "advance" }
  | { type: "mode"; mode: Mode }
  | { type: "decide"; pair: PairId; call: Call }
  | { type: "acceptConfident" }
  | { type: "takeBack"; pair: PairId }
  | { type: "tick"; ticked: boolean }
  | { type: "unmerge" }
  | { type: "jump"; step: number };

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

/** The switch's two positions. AI helps; it is never said to decide. */
export const MODE_LABEL: Record<Mode, string> = { you: "You decide", ai: "Let AI help" };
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

/** The model's answer on one pair, as `propose.ts` shapes it. */
export type Recommendation = {
  verdict: Call | "unsure";
  /** The model's own confidence, 0–1. Distinct from the matcher's score. */
  confidence: number;
  /** The one line shown beside the verdict. */
  reason: string;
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
  /** An illustrative recommendation, as the product's adjudicator returns one. */
  ai: Recommendation;
  /** The call the poster and "Play it for me" make. */
  usual: Call;
};

/**
 * The review queue: the three pairs the first step drops in the band, one of
 * them Meridian's. Fictional, like every record on the site, and they carry
 * no contact details. The recommendations cover the three answers the
 * product's adjudicator can give: one confident merge, one confident "keep
 * separate", and one it is not sure about, which stays with the person.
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
    evidence: "The name and the mailbox agree; the city differs.",
    ai: {
      verdict: "unsure",
      confidence: 0.55,
      reason: "One firm that moved, or two that share a name: nothing here settles it.",
    },
    usual: "apart",
  },
];

/** The records in the queue, and so the entities they start as. */
export const QUEUE_RECORDS = GREY_PAIRS.length * 2;

/**
 * At or above this, a recommendation counts as confident and "Accept the
 * confident ones" includes it. An illustrative setting, shown on screen.
 */
export const AI_CONFIDENT = 0.8;

export function pairOf(id: PairId): GreyPair {
  const pair = GREY_PAIRS.find((candidate) => candidate.id === id);
  if (!pair) throw new Error(`unknown pair ${id}`);
  return pair;
}

export function isConfident(pair: GreyPair): boolean {
  return pair.ai.verdict !== "unsure" && pair.ai.confidence >= AI_CONFIDENT;
}

export function percent(confidence: number): string {
  return `${(confidence * 100).toFixed(0)}%`;
}

/** The call made on a pair, if one has been. */
export function callOn(state: AuditState, id: PairId): Made | undefined {
  return state.calls.find((made) => made.pair === id);
}

/** The pairs still waiting for a call, in queue order. The first is on top. */
export function pendingPairs(state: AuditState): GreyPair[] {
  return GREY_PAIRS.filter((pair) => !callOn(state, pair.id));
}

/** The waiting pairs "Accept the confident ones" would accept. */
export function confidentPending(state: AuditState): GreyPair[] {
  return state.mode === "ai" ? pendingPairs(state).filter(isConfident) : [];
}

/** How a call relates to the recommendation the person could see. */
function stance(mode: Mode, pair: GreyPair, call: Call): Made["ai"] {
  if (mode !== "ai" || !isConfident(pair)) return null;
  return pair.ai.verdict === call ? "accepted" : "overridden";
}

/** The entities the queue's records sit in: each merge makes two into one. */
export function entityCount(state: AuditState): number {
  return QUEUE_RECORDS - state.calls.filter((made) => made.call === "merge").length;
}

/** The choice "Play it for me" makes on Meridian's pair, and a jump fills in. */
export const USUAL_DECISION: Call = pairOf("meridian").usual;

export const AUDIT_START: AuditState = { scene: "zone", mode: "you", calls: [], ticked: false };

/**
 * The poster: the end of the usual path, which is "Play it for me": AI on, the
 * two confident recommendations accepted, the pair AI was not sure about kept
 * separate by the person, and the record that joined by mistake unmerged.
 * Reduced motion, the page without JavaScript and the visual baseline all show
 * it, because it tells the whole story on its own: two corrected entities, the
 * rules, and the history.
 */
export const AUDIT_POSTER: AuditState = {
  scene: "holds",
  mode: "ai",
  calls: [
    { pair: "meridian", call: "merge", ai: "accepted" },
    { pair: "wrenfield", call: "apart", ai: "accepted" },
    { pair: "fennick", call: "apart", ai: null },
  ],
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
      // Turning AI on shows recommendations. It writes nothing.
      return deciding(state.scene) && state.mode !== action.mode
        ? { ...state, mode: action.mode }
        : state;
    case "decide": {
      if (state.scene !== "call" || callOn(state, action.pair)) return state;
      const made: Made = {
        pair: action.pair,
        call: action.call,
        ai: stance(state.mode, pairOf(action.pair), action.call),
      };
      return settle({ ...state, calls: [...state.calls, made] });
    }
    case "acceptConfident": {
      const accepted = confidentPending(state);
      if (state.scene !== "call" || accepted.length === 0) return state;
      const made = accepted.map(
        (pair): Made => ({ pair: pair.id, call: pair.ai.verdict as Call, ai: "accepted" }),
      );
      return settle({ ...state, calls: [...state.calls, ...made] });
    }
    case "takeBack":
      if (!deciding(state.scene) || !callOn(state, action.pair)) return state;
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
  }
}

/** Every call made, plus the usual one on each pair still waiting. */
export function withUsualCalls(state: AuditState): readonly Made[] {
  const filled = pendingPairs(state).map(
    (pair): Made => ({ pair: pair.id, call: pair.usual, ai: stance(state.mode, pair, pair.usual) }),
  );
  return [...state.calls, ...filled];
}

/** The start of a step. Jumping ahead fills in the calls it skipped. */
function jumpTo(state: AuditState, step: number): AuditState {
  if (step <= 0) return AUDIT_START;
  if (step === 1) return { scene: "call", mode: state.mode, calls: [], ticked: false };
  const calls = withUsualCalls(state);
  if (step === 2) return { scene: "audit", mode: state.mode, calls, ticked: false };
  return { scene: "holds", mode: state.mode, calls, ticked: true };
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
  const call = meridianCall(state);
  if (call) rules.push({ kind: ruleKind(call), a: "salesforce", b: "api", why: "your review call" });
  if (state.scene === "unmerged" || state.scene === "holds") {
    rules.push({ kind: "never", a: "ltd", b: "salesforce", why: "your unmerge" });
  }
  return rules;
}

/** Who a call's rule is credited to, in the queue's rule list. Always the person. */
export function creditFor(made: Made): string {
  if (made.ai === "accepted") return "AI recommended · you accepted";
  if (made.ai === "overridden") return "You overrode the AI";
  return "Your call";
}

/** The sentence a call leaves in the history, after "You". */
export function callEntry(made: Made): string {
  const pair = pairOf(made.pair);
  const action =
    made.call === "merge"
      ? `merged ${pair.name} (${pair.link})`
      : `kept ${pair.name} (${pair.link}) separate`;
  const how =
    made.ai === "accepted"
      ? ", accepting the AI recommendation"
      : made.ai === "overridden"
        ? ", overriding the AI recommendation"
        : "";
  const rule = made.call === "merge" ? "Always-match" : "Never-match";
  return `${action}${how}. ${rule} rule written.`;
}

export type HistoryEntry = { who: string; what: string };

/** The audit trail the film builds, oldest first. Every call is the person's. */
export function historyAt(state: AuditState): HistoryEntry[] {
  const entries: HistoryEntry[] = state.calls.map((made) => ({
    who: "You",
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
    const options: Made[] = (["merge", "apart"] as const).flatMap((call) =>
      (["accepted", "overridden", null] as const).map((ai) => ({ pair: pair.id, call, ai })),
    );
    const sentences = options.map(callEntry);
    return sentences.reduce((a, b) => (b.length > a.length ? b : a));
  });
  return [
    ...longest.map((what) => ({ who: "You", what })),
    ...historyAt({ ...AUDIT_POSTER, calls: [] }),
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
export const CLOSE_EXPLAINED = explainScore(pairOf("meridian"));

/** What the AI says about a pair, in one line before its reason. */
export function recommendationHeadline(pair: GreyPair): string {
  if (pair.ai.verdict === "unsure")
    return `AI is not sure (${percent(pair.ai.confidence)}) · left for you`;
  return `AI recommends: ${CALL_LABEL[pair.ai.verdict]} · ${percent(pair.ai.confidence)} sure`;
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
      if (!isConfident(top))
        return `AI is not sure about ${top.name} (${percent(top.ai.confidence)}), so it is left for you. Merge the pair, or keep it separate.`;
      return `AI recommends ${top.ai.verdict === "merge" ? "merging" : "keeping"} ${top.name}${top.ai.verdict === "apart" ? " separate" : ""}, ${percent(top.ai.confidence)} sure. Accept it in one click, or override it: the call is yours.`;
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
  return `Queue clear: ${String(state.calls.length)} rules written, and these ${String(QUEUE_RECORDS)} records are now ${String(count)} entities. Any call can still be taken back.`;
}

/**
 * Every sentence the status line can say. The line reserves the height of the
 * longest, so the page under the film never moves as it changes.
 */
export function allStatuses(): string[] {
  const states: AuditState[] = [AUDIT_START];
  for (const mode of ["you", "ai"] as const) {
    // Each pair on top of the queue, in each mode.
    for (const [index] of GREY_PAIRS.entries()) {
      const calls = GREY_PAIRS.slice(0, index).map(
        (pair): Made => ({ pair: pair.id, call: pair.usual, ai: null }),
      );
      states.push({ scene: "call", mode, calls, ticked: false });
    }
  }
  // The queue cleared with every number of merges.
  for (let merges = 0; merges <= GREY_PAIRS.length; merges += 1) {
    const calls = GREY_PAIRS.map(
      (pair, index): Made => ({ pair: pair.id, call: index < merges ? "merge" : "apart", ai: null }),
    );
    states.push({ scene: "called", mode: "you", calls, ticked: false });
  }
  const done = withUsualCalls(AUDIT_START);
  states.push(
    { scene: "audit", mode: "you", calls: done, ticked: false },
    { scene: "audit", mode: "you", calls: done, ticked: true },
    { scene: "unmerged", mode: "you", calls: done, ticked: true },
    AUDIT_POSTER,
  );
  return [...new Set(states.map(statusAt))];
}
