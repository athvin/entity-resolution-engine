/**
 * /features/matching's mapping desk as data: a messy file, the Accounts
 * dataset it is mapped onto, and everything the visitor's choices lead to.
 * Pure, so the desk (mapping-desk.tsx) only draws and times it, and a unit
 * test holds every claim it makes to the product.
 *
 * Each rule here is one the product verifiably applies, and most are the
 * product's own code rather than a copy of it:
 * - **The attributes are the account type's own** (`ACCOUNT_CANONICAL_ATTRIBUTES`,
 *   labelled as the app labels them), and every one must be mapped before a
 *   source can be created, as the new-source wizard requires.
 * - **An attribute takes one column, and a column feeds one attribute**, the
 *   shape of a source's `columns:` block and the rule `parseMappings` enforces
 *   on the model's answer. A second column dropped on a taken attribute is
 *   caught and asked about; nothing is silently replaced.
 * - **AI suggests; a person confirms.** "Suggest with AI" fills only what is
 *   still empty, never overwrites a choice already made, and leaves anything it
 *   is unsure of (the product's prompt asks it to omit over a guess). It is sent
 *   column names and value shapes from `shapeOf`, never a value. The product
 *   returns a reason with each suggestion and no confidence figure, so the desk
 *   shows a reason and no number.
 * - **The record id names one row.** Its verdict is the wizard's own
 *   `checkIntegrity` run over this file: a repeated or blank id blocks the
 *   file, because a repeat overwrites a row with no error anywhere. Which rows
 *   are the same account is matching's job, not the id's.
 * - **Columns left unmapped are kept**, as the wizard says, not dropped.
 *
 * The file is fictional. Meridian Supply's rows reuse the raw values its
 * Salesforce and CSV records carry on every other page (meridian.ts), and the
 * other companies are the ones the home audit names; the grain-mismatch moment
 * (a contacts file in an account dataset) waits on #1612 and is not shown.
 */
import { DEMO_DATASETS, GRAIN_LABEL } from "../demo/story-model";
import { ACCOUNT_GOLDEN_ATTRIBUTES } from "@/lib/domain/attributes";
import { ACCOUNT_CANONICAL_ATTRIBUTES, parseCsv, profileCsv } from "@/lib/domain/csv-profile";
import { checkIntegrity, type Finding } from "@/lib/domain/integrity";
import { shapeOf } from "@/lib/schema-ai/redact";
import { MERIDIAN_ENTITY, MERIDIAN_NAME, MERIDIAN_SOURCES } from "./meridian";

/* ── The dataset ─────────────────────────────────────────────────────────── */

const ACCOUNTS = DEMO_DATASETS[0];

/** Home 03's Accounts dataset: the promise the page opens on. */
export const DATASET = {
  name: ACCOUNTS.name,
  promise: ACCOUNTS.grainLine,
  holds: GRAIN_LABEL[ACCOUNTS.grain],
} as const;

export type Attribute = (typeof ACCOUNT_CANONICAL_ATTRIBUTES)[number];

/** The canonical key's golden-record counterpart, where the two are spelled apart. */
const GOLDEN_KEY: Partial<Record<Attribute, string>> = { phone: "phone_e164" };

function labelOf(attribute: Attribute): string {
  const key = GOLDEN_KEY[attribute] ?? attribute;
  const golden = ACCOUNT_GOLDEN_ATTRIBUTES.find((descriptor) => descriptor.key === key);
  if (!golden) throw new Error(`no label for ${attribute}`);
  return golden.label;
}

/** What an account source is mapped onto, in the product's order and words. */
export const ATTRIBUTES: readonly { key: Attribute; label: string }[] =
  ACCOUNT_CANONICAL_ATTRIBUTES.map((key) => ({ key, label: labelOf(key) }));

export function attributeLabel(attribute: Attribute): string {
  return ATTRIBUTES.find((entry) => entry.key === attribute)?.label ?? attribute;
}

/** Where the record id goes: not an attribute, so no column is moved to fill it. */
export const RECORD_ID = "record_id" as const;
export type Target = Attribute | typeof RECORD_ID;

/* ── The file ────────────────────────────────────────────────────────────── */

export const FILE = { name: "accounts.csv", via: "CSV upload" } as const;

/**
 * The file's header, as a CRM export spells it. None of these is a name the
 * wizard's header hints recognise, which is the file AI help exists for.
 */
export const COLUMNS = [
  "Acct ID",
  "Acct Name",
  "DBA",
  "Web",
  "Ph#",
  "Addr1",
  "Locality",
  "St",
  "Post Cd",
  "Owner",
] as const;
export type Column = (typeof COLUMNS)[number];

export type FileRow = { cells: Readonly<Record<Column, string>>; entity: string };

const SALESFORCE = MERIDIAN_SOURCES[0];
const CSV = MERIDIAN_SOURCES[1];

/** The entities the other companies resolve to, as the home audit numbers them. */
const WRENFIELD_PEDIATRICS = "E-1187";
const WRENFIELD_DENTAL = "E-1190";
const FENNICK = "E-1312";

/** The name each account's golden record carries. */
export const ACCOUNT_NAMES: Readonly<Record<string, string>> = {
  [MERIDIAN_ENTITY]: MERIDIAN_NAME,
  [WRENFIELD_PEDIATRICS]: "Wrenfield Pediatrics",
  [WRENFIELD_DENTAL]: "Wrenfield Family Dental",
  [FENNICK]: "Fennick & Rowe Interiors",
};

/**
 * Eight rows, four accounts. Two Wrenfield practices share a building and a
 * front desk, and stay two accounts, as the home audit keeps them.
 */
export const ROWS: readonly FileRow[] = [
  {
    entity: MERIDIAN_ENTITY,
    cells: {
      "Acct ID": "AC-0042",
      "Acct Name": SALESFORCE.raw.name,
      DBA: "",
      Web: "meridiansupply.example",
      "Ph#": SALESFORCE.raw.phone,
      Addr1: SALESFORCE.raw.address,
      Locality: "San Francisco",
      St: "CA",
      "Post Cd": "94107",
      Owner: "J. Ortiz",
    },
  },
  {
    entity: WRENFIELD_PEDIATRICS,
    cells: {
      "Acct ID": "AC-0115",
      "Acct Name": "Wrenfield Pediatrics",
      DBA: "",
      Web: "wrenfieldpeds.example",
      "Ph#": "(503) 555-0187",
      Addr1: "400 Alder Ave, Suite 2",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97205",
      Owner: "M. Chen",
    },
  },
  {
    entity: MERIDIAN_ENTITY,
    cells: {
      "Acct ID": "AC-0117",
      "Acct Name": CSV.raw.name,
      DBA: "Meridian",
      Web: "www.meridiansupply.example",
      "Ph#": CSV.raw.phone,
      Addr1: CSV.raw.address,
      Locality: "San Francisco",
      St: "CA",
      "Post Cd": "94107",
      Owner: "J. Ortiz",
    },
  },
  {
    entity: FENNICK,
    cells: {
      "Acct ID": "AC-0203",
      "Acct Name": "Fennick & Rowe Interiors",
      DBA: "Fennick & Rowe",
      Web: "fennickrowe.example",
      "Ph#": "(503) 555-0163",
      Addr1: "61 Pine St",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97204",
      Owner: "A. Okafor",
    },
  },
  {
    entity: WRENFIELD_DENTAL,
    cells: {
      "Acct ID": "AC-0291",
      "Acct Name": "Wrenfield Family Dental",
      DBA: "",
      Web: "wrenfielddental.example",
      "Ph#": "(503) 555-0187",
      Addr1: "400 Alder Ave, Suite 5",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97205",
      Owner: "M. Chen",
    },
  },
  {
    entity: MERIDIAN_ENTITY,
    cells: {
      "Acct ID": "AC-0388",
      "Acct Name": "Meridian Supply Inc",
      DBA: "",
      Web: "meridiansupply.example",
      "Ph#": "+1 415 555 0142",
      Addr1: "18 Mercer St",
      Locality: "SF",
      St: "CA",
      "Post Cd": "94107",
      Owner: "R. Vale",
    },
  },
  {
    entity: WRENFIELD_PEDIATRICS,
    cells: {
      "Acct ID": "AC-0415",
      "Acct Name": "Wrenfield Pediatrics",
      DBA: "",
      Web: "wrenfieldpeds.example",
      "Ph#": "503-555-0187",
      Addr1: "400 Alder Avenue, Ste 2",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97205",
      Owner: "M. Chen",
    },
  },
  {
    entity: FENNICK,
    cells: {
      "Acct ID": "AC-0433",
      "Acct Name": "Fennick and Rowe Interiors",
      DBA: "",
      Web: "www.fennickrowe.example",
      "Ph#": "503.555.0163",
      Addr1: "61 Pine Street",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97204",
      Owner: "A. Okafor",
    },
  },
];

function csvCell(value: string): string {
  return /[",\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value;
}

/** The file as it would be uploaded, so the product's own parser reads it. */
export const FILE_TEXT = [
  COLUMNS.map(csvCell).join(","),
  ...ROWS.map((row) => COLUMNS.map((column) => csvCell(row.cells[column])).join(",")),
].join("\n");

const PARSED = parseCsv(FILE_TEXT);
const PROFILE = profileCsv(FILE_TEXT);

/** The file's column profile, through the wizard's own `profileCsv`. */
export function fillRate(column: Column): number {
  return PROFILE.columns.find((entry) => entry.name === column)?.fillRate ?? 0;
}

/** The shapes AI is sent for a column, through the product's `shapeOf`. */
export function shapesOf(column: Column): string[] {
  const samples = PROFILE.columns.find((entry) => entry.name === column)?.samples ?? [];
  return [...new Set(samples.map(shapeOf))].slice(0, 2);
}

/* ── The accounts the rows fold into ─────────────────────────────────────── */

export type Account = { entity: string; name: string; rows: readonly number[] };

/** The rows grouped by the account they resolve to, in order of first appearance. */
export const ACCOUNTS_FOLDED: readonly Account[] = ROWS.reduce<Account[]>((groups, row, index) => {
  const group = groups.find((candidate) => candidate.entity === row.entity);
  if (group) group.rows = [...group.rows, index];
  else
    groups.push({
      entity: row.entity,
      name: ACCOUNT_NAMES[row.entity] ?? row.entity,
      rows: [index],
    });
  return groups;
}, []);

/** Where a row sits once folded: its account's slot, and its place in that stack. */
export function foldSlot(row: number): { group: number; member: number } {
  const group = ACCOUNTS_FOLDED.findIndex((account) => account.rows.includes(row));
  const member = ACCOUNTS_FOLDED[group]?.rows.indexOf(row) ?? 0;
  return { group, member };
}

export function plural(count: number, one: string, many = `${one}s`): string {
  return `${String(count)} ${count === 1 ? one : many}`;
}

/* ── AI ───────────────────────────────────────────────────────────────────── */

export type Suggestion = { attribute: Attribute; column: Column; reason: string };

/**
 * What the model answers for this file: an attribute, a column and one
 * reason each, the product's response shape. Illustrative wording, kept to
 * what the model is shown (a name, a fill rate, value shapes). `St` could be a
 * street or a state, so it is left for the person, as the prompt asks.
 */
export const AI_ANSWER: readonly Suggestion[] = [
  {
    attribute: "company_name",
    column: "Acct Name",
    reason: "Acct is short for account; filled on every row.",
  },
  {
    attribute: "domain",
    column: "Web",
    reason: `Values shaped ${shapesOf("Web").join(" and ")}: web addresses.`,
  },
  {
    attribute: "phone",
    column: "Ph#",
    reason: `Shaped ${shapesOf("Ph#").join(" and ")}; # means number.`,
  },
  { attribute: "addr_street", column: "Addr1", reason: "A number, then words: a street line." },
  { attribute: "addr_city", column: "Locality", reason: "Locality means the town or city." },
  { attribute: "addr_postal", column: "Post Cd", reason: "Digits only, and Cd is short for code." },
];

/** The column the person maps that AI left: the one a scripted run maps by hand. */
export const LEFT_FOR_YOU: Suggestion = { attribute: "addr_region", column: "St", reason: "" };

/** The decoy: a second name column a person might also drop on Company. */
export const DECOY: { column: Column; attribute: Attribute } = {
  column: "DBA",
  attribute: "company_name",
};

/* ── State ────────────────────────────────────────────────────────────────── */

export type Conflict = { attribute: Attribute; column: Column };

/** What just happened, which the status line puts into words. */
export type Note =
  | { kind: "start" }
  | { kind: "idle" }
  | { kind: "picked"; column: Column }
  | { kind: "mapped"; column: Column; attribute: Attribute; from: Attribute | null }
  | { kind: "unmapped"; column: Column; attribute: Attribute }
  | { kind: "conflict" }
  | { kind: "kept"; conflict: Conflict; kept: Column }
  | { kind: "replaced"; conflict: Conflict; was: Column }
  | { kind: "asking" }
  | { kind: "suggested"; suggestion: Suggestion }
  | { kind: "answered"; filled: number }
  | { kind: "recordId"; column: Column }
  | { kind: "recordIdCleared" }
  | { kind: "folded" };

export type DeskState = {
  mapping: Readonly<Partial<Record<Attribute, Column>>>;
  /** AI's reason, on the attributes it filled that nobody has changed since. */
  reasons: Readonly<Partial<Record<Attribute, string>>>;
  recordId: Column | null;
  /** A column picked up with a tap or the keyboard, waiting for a place. */
  picked: Column | null;
  /** A second column dropped on a taken attribute, waiting for the person. */
  conflict: Conflict | null;
  /** Whether AI has been asked, and whether its answer is in. */
  ai: "idle" | "asking" | "answered";
  /** How many attributes AI filled since it was last asked. */
  aiFilled: number;
  folded: boolean;
  note: Note;
};

export type DeskAction =
  | { type: "pick"; column: Column | null }
  | { type: "place"; column: Column; target: Target }
  | { type: "unmap"; attribute: Attribute }
  | { type: "clearRecordId" }
  | { type: "resolve"; use: "kept" | "dropped" }
  | { type: "ask" }
  | { type: "suggest"; suggestion: Suggestion }
  | { type: "answered" }
  | { type: "fold" }
  | { type: "reset" };

export const DESK_START: DeskState = {
  mapping: {},
  reasons: {},
  recordId: null,
  picked: null,
  conflict: null,
  ai: "idle",
  aiFilled: 0,
  folded: false,
  note: { kind: "start" },
};

/** The attribute a column feeds, if any. */
export function attributeOf(state: DeskState, column: Column): Attribute | null {
  for (const { key } of ATTRIBUTES) if (state.mapping[key] === column) return key;
  return null;
}

export function unmappedAttributes(state: DeskState): Attribute[] {
  return ATTRIBUTES.filter(({ key }) => !state.mapping[key]).map(({ key }) => key);
}

/** Columns that feed nothing and do not name the row: kept, not dropped. */
export function keptColumns(state: DeskState): Column[] {
  return COLUMNS.filter((column) => !attributeOf(state, column) && column !== state.recordId);
}

/**
 * What AI would suggest now: its answer, less anything already settled in
 * either direction, which is the rule `parseMappings` applies.
 */
export function aiQueue(state: DeskState): Suggestion[] {
  const taken = new Set(Object.values(state.mapping));
  return AI_ANSWER.filter(
    (suggestion) => !state.mapping[suggestion.attribute] && !taken.has(suggestion.column),
  );
}

/** "Suggest with AI" is offered only while something is unmapped, as in the wizard. */
export function canAsk(state: DeskState): boolean {
  return state.ai !== "asking" && unmappedAttributes(state).length > 0;
}

/** The record id's verdict: the wizard's `checkIntegrity` over this file. */
export function recordIdFinding(column: Column): Finding | null {
  const header = PARSED[0] ?? [];
  const findings = checkIntegrity({
    columns: PROFILE.columns,
    rowCount: PROFILE.rowCount,
    idColumn: column,
    mapping: {},
    rows: PARSED.slice(1),
    header,
  });
  return (
    findings.find((finding) => finding.severity === "block" && finding.column === column) ?? null
  );
}

/** Everything still standing between the visitor and the run, in their words. */
export function missing(state: DeskState): string[] {
  const out: string[] = [];
  const unmapped = unmappedAttributes(state);
  if (unmapped.length > 0) out.push(`map ${unmapped.map(attributeLabel).join(", ")}`);
  if (state.conflict) out.push(`settle ${attributeLabel(state.conflict.attribute)}`);
  if (state.recordId === null) out.push("choose the record id");
  else if (recordIdFinding(state.recordId)) out.push("choose a record id that does not repeat");
  return out;
}

export function ready(state: DeskState): boolean {
  return missing(state).length === 0;
}

function withoutColumn(
  mapping: DeskState["mapping"],
  column: Column,
): Partial<Record<Attribute, Column>> {
  const next: Partial<Record<Attribute, Column>> = {};
  for (const { key } of ATTRIBUTES) {
    const mapped = mapping[key];
    if (mapped && mapped !== column) next[key] = mapped;
  }
  return next;
}

function withoutReason(
  reasons: DeskState["reasons"],
  ...attributes: (Attribute | null)[]
): Partial<Record<Attribute, string>> {
  return Object.fromEntries(
    Object.entries(reasons).filter(([key]) => !attributes.includes(key as Attribute)),
  );
}

/** Put a column on an attribute, moving it if it fed another one. */
function map(state: DeskState, column: Column, attribute: Attribute): DeskState {
  const from = attributeOf(state, column);
  const mapping = { ...withoutColumn(state.mapping, column), [attribute]: column };
  return {
    ...state,
    mapping,
    reasons: withoutReason(state.reasons, from, attribute),
    conflict: null,
    picked: null,
    folded: false,
    note: { kind: "mapped", column, attribute, from: from === attribute ? null : from },
  };
}

export function reduceDesk(state: DeskState, action: DeskAction): DeskState {
  switch (action.type) {
    case "pick":
      if (action.column === null) return { ...state, picked: null, note: { kind: "idle" } };
      return {
        ...state,
        picked: action.column,
        conflict: null,
        note: { kind: "picked", column: action.column },
      };

    case "place": {
      const { column, target } = action;
      if (target === RECORD_ID) {
        return {
          ...state,
          recordId: column,
          picked: null,
          conflict: null,
          folded: false,
          note: { kind: "recordId", column },
        };
      }
      const holder = state.mapping[target];
      if (holder === column) return { ...state, picked: null, conflict: null };
      // Two columns for one attribute is caught, never silently replaced.
      if (holder) {
        return {
          ...state,
          picked: null,
          conflict: { attribute: target, column },
          folded: false,
          note: { kind: "conflict" },
        };
      }
      return map(state, column, target);
    }

    case "unmap": {
      const column = state.mapping[action.attribute];
      if (!column) return state;
      return {
        ...state,
        mapping: withoutColumn(state.mapping, column),
        reasons: withoutReason(state.reasons, action.attribute),
        conflict: null,
        folded: false,
        note: { kind: "unmapped", column, attribute: action.attribute },
      };
    }

    case "clearRecordId":
      return { ...state, recordId: null, folded: false, note: { kind: "recordIdCleared" } };

    case "resolve": {
      const { conflict } = state;
      if (!conflict) return state;
      const holder = state.mapping[conflict.attribute];
      if (!holder) return { ...state, conflict: null };
      if (action.use === "kept") {
        return { ...state, conflict: null, note: { kind: "kept", conflict, kept: holder } };
      }
      const next = map(state, conflict.column, conflict.attribute);
      return { ...next, note: { kind: "replaced", conflict, was: holder } };
    }

    case "ask":
      if (!canAsk(state)) return state;
      return {
        ...state,
        ai: "asking",
        aiFilled: 0,
        picked: null,
        conflict: null,
        note: { kind: "asking" },
      };

    case "suggest": {
      const { suggestion } = action;
      // Never over a person's choice: one made while the answer was on its way wins.
      if (state.ai !== "asking") return state;
      if (!aiQueue(state).some((queued) => queued.attribute === suggestion.attribute)) return state;
      if (!AI_ANSWER.includes(suggestion)) return state;
      return {
        ...state,
        mapping: { ...state.mapping, [suggestion.attribute]: suggestion.column },
        reasons: { ...state.reasons, [suggestion.attribute]: suggestion.reason },
        aiFilled: state.aiFilled + 1,
        folded: false,
        note: { kind: "suggested", suggestion },
      };
    }

    case "answered": {
      if (state.ai !== "asking") return state;
      return { ...state, ai: "answered", note: { kind: "answered", filled: state.aiFilled } };
    }

    case "fold":
      if (!ready(state)) return state;
      return { ...state, folded: true, picked: null, note: { kind: "folded" } };

    case "reset":
      return DESK_START;
  }
}

/* ── Words ────────────────────────────────────────────────────────────────── */

/** The record id's line in its slot: the check's outcome, in the desk's words. */
export function recordIdLine(column: Column): string {
  const finding = recordIdFinding(column);
  if (!finding)
    return `${plural(ROWS.length, "row")}, ${plural(ROWS.length, "id")}: each row named once.`;
  if (finding.message.includes("empty"))
    return `Empty on ${plural(finding.rows ?? 0, "row")}: a row without an id cannot be addressed.`;
  return `Repeats on ${plural(finding.rows ?? 0, "row")}: a later row would overwrite an earlier one.`;
}

/** The status line: what just happened, then what is left. Announced politely. */
export function statusOf(state: DeskState): string {
  const { note } = state;
  const left = missing(state);
  const next = left.length > 0 ? ` Still to do: ${left.join("; ")}.` : " Ready: find the accounts.";
  switch (note.kind) {
    case "start":
      return "Drag a column onto an attribute, or select one and then the other. Or ask AI.";
    case "idle":
      return `Nothing picked up.${next}`;
    case "picked":
      return `${note.column} picked up. Choose where it goes, or press Escape.`;
    case "mapped":
      return note.from
        ? `${note.column} moved from ${attributeLabel(note.from)} to ${attributeLabel(note.attribute)}.${next}`
        : `${note.column} → ${attributeLabel(note.attribute)}.${next}`;
    case "unmapped":
      return `${note.column} no longer feeds ${attributeLabel(note.attribute)}.${next}`;
    case "conflict": {
      const conflict = state.conflict;
      if (!conflict) return next.trim();
      const holder = state.mapping[conflict.attribute] ?? "";
      return `Caught: ${attributeLabel(conflict.attribute)} already takes ${holder}, and an attribute takes one column. Keep ${holder}, or use ${conflict.column} instead?`;
    }
    case "kept":
      return `${attributeLabel(note.conflict.attribute)} keeps ${note.kept}; ${note.conflict.column} stays with the record, unmapped.${next}`;
    case "replaced":
      return `${attributeLabel(note.conflict.attribute)} now takes ${note.conflict.column} instead of ${note.was}.${next}`;
    case "asking":
      return "Asking AI. It sees column names and value shapes, never a value.";
    case "suggested":
      return `AI suggests ${note.suggestion.column} → ${attributeLabel(note.suggestion.attribute)}.`;
    case "answered": {
      const unsure = unmappedAttributes(state).map(attributeLabel);
      const filled =
        note.filled === 0
          ? "AI had nothing it was confident about. Map the rest yourself."
          : `AI filled ${String(note.filled)}: check each before you go on.`;
      const leftOver = unsure.length > 0 ? ` It left ${unsure.join(", ")} for you.` : "";
      return `${filled}${leftOver}${left.length > 0 ? next : " Ready: find the accounts."}`;
    }
    case "recordId": {
      const finding = recordIdFinding(note.column);
      return finding
        ? `Caught: ${note.column} cannot be the record id. ${recordIdLine(note.column)} Rows that are the same account are matching's job, not the id's.`
        : `${note.column} names each row.${next}`;
    }
    case "recordIdCleared":
      return `No record id.${next}`;
    case "folded": {
      const accounts = ACCOUNTS_FOLDED.length;
      const meridian = ACCOUNTS_FOLDED.find((account) => account.entity === MERIDIAN_ENTITY);
      return `${plural(ROWS.length, "row")}, ${plural(accounts, "account")}. ${MERIDIAN_NAME}'s ${plural(meridian?.rows.length ?? 0, "row")} are one account, ${MERIDIAN_ENTITY}.`;
    }
  }
}

/* ── "Play it for me" ─────────────────────────────────────────────────────── */

/**
 * The usual path, as actions: ask AI and take its answer, try the second
 * name column on Company and keep the first, map the column AI left, try a
 * record id that repeats, then one that does not, and find the accounts.
 */
export function playScript(): DeskAction[] {
  const steps: DeskAction[] = [{ type: "reset" }, { type: "ask" }];
  for (const suggestion of aiQueue(reduceDesk(DESK_START, { type: "ask" })))
    steps.push({ type: "suggest", suggestion });
  steps.push(
    { type: "answered" },
    { type: "place", column: DECOY.column, target: DECOY.attribute },
    { type: "resolve", use: "kept" },
    { type: "place", column: LEFT_FOR_YOU.column, target: LEFT_FOR_YOU.attribute },
    { type: "place", column: "Acct Name", target: RECORD_ID },
    { type: "place", column: "Acct ID", target: RECORD_ID },
    { type: "fold" },
  );
  return steps;
}

/** Every status the desk can print along the usual path, for the copy test. */
export function scriptedStatuses(): string[] {
  let state = DESK_START;
  const out = [statusOf(state)];
  for (const action of playScript()) {
    state = reduceDesk(state, action);
    out.push(statusOf(state));
  }
  return out;
}

/** The desk at the end of the usual path: the poster a reader can reach in one press. */
export const DESK_PLAYED: DeskState = playScript().reduce(reduceDesk, DESK_START);
