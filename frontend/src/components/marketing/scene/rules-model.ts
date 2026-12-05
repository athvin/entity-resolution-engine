/**
 * /features/golden-records' rule desk as data: Meridian Supply's three source
 * records, the rule the visitor picks for each field, the order they trust the
 * sources in, and the golden record those choices produce. Pure, so the desk
 * and the trace (golden-rules.tsx) only draw it, and a unit test holds every
 * outcome to the product's arithmetic.
 *
 * Each step is one the product takes (`er-golden` `survivorship.rs`):
 * - **A field's chain is a total order over the entity's member records.**
 *   The visitor's rule comes first, then the trusted-source order breaks any
 *   tie, so the block a choice writes is `[<rule>, source_priority]`, or
 *   `[source_priority]` alone. The product appends its own terminal
 *   tiebreak; it never needs to act here, because trust ranks are distinct.
 * - **The four rules are the product's tokens**, ranking as its SQL does:
 *   `recency` by the source's last change, `most_common` by how many members
 *   hold the same cleaned value, `completeness` by a value being present and
 *   then by its length, `source_priority` by the source's `priority_rank`
 *   (1 is trusted most).
 * - **The address is one decision.** Its parts survive together from the
 *   record that wins (the built-in `address` group), ranked on the whole.
 * - **The keys are an account dataset's**: `company_name`, `domain`,
 *   `phone_e164` and the `address` group, each of which needs a chain.
 * - **The rule that decided is recorded**: the first in the chain that put the
 *   winner ahead, which is what the trace explains.
 *
 * Every value is Meridian's own (meridian.ts), so a field on this page can
 * never disagree with the same field elsewhere. The golden record shows a
 * name and an address as their winning record wrote them, and a domain and a
 * phone number cleaned, as `MERIDIAN_GOLDEN` does.
 *
 * AI-suggested rules wait on #1617. `diffRules` is the shape such a
 * suggestion would arrive in; nothing on the page shows one yet.
 */
import {
  MERIDIAN_ENTITY,
  MERIDIAN_NAME,
  MERIDIAN_SOURCES,
  type MeridianSource,
  type MeridianSourceKey,
} from "./meridian";

export type FieldKey = "company_name" | "domain" | "phone_e164" | "address";
export type RuleKey = "recency" | "most_common" | "completeness" | "source_priority";

/** The four rules, in the product's tokens and the page's words. */
export const RULES: readonly { key: RuleKey; label: string; phrase: string }[] = [
  { key: "recency", label: "Most recent", phrase: "the most recent value" },
  { key: "most_common", label: "Most common", phrase: "the most common value" },
  { key: "completeness", label: "Most complete", phrase: "the most complete value" },
  { key: "source_priority", label: "Trusted source", phrase: "the source you trust most" },
];

export function ruleOf(key: RuleKey): (typeof RULES)[number] {
  const rule = RULES.find((candidate) => candidate.key === key);
  if (!rule) throw new Error(`no rule ${key}`);
  return rule;
}

type Values = MeridianSource["raw"];

/** The fields, as an account's golden record holds them. */
export const FIELDS: readonly {
  key: FieldKey;
  label: string;
  /** What the rule ranks: the cleaned value. */
  ranked: keyof Values;
  /** What the golden record shows, from the winning record. */
  shown: "raw" | "clean";
}[] = [
  { key: "company_name", label: "Name", ranked: "name", shown: "raw" },
  { key: "domain", label: "Domain", ranked: "domain", shown: "clean" },
  { key: "phone_e164", label: "Phone", ranked: "phone", shown: "clean" },
  { key: "address", label: "Address", ranked: "address", shown: "raw" },
];

export function fieldOf(key: FieldKey): (typeof FIELDS)[number] {
  const field = FIELDS.find((candidate) => candidate.key === key);
  if (!field) throw new Error(`no field ${key}`);
  return field;
}

/** The source names a config declares them under. */
export const SOURCE_TOKEN: Record<MeridianSourceKey, string> = {
  salesforce: "salesforce",
  csv: "csv_upload",
  api: "api",
};

export function sourceOf(key: MeridianSourceKey): MeridianSource {
  const source = MERIDIAN_SOURCES.find((candidate) => candidate.key === key);
  if (!source) throw new Error(`no source ${key}`);
  return source;
}

export type Rules = Readonly<Record<FieldKey, RuleKey>>;
/** Most trusted first. */
export type Trust = readonly MeridianSourceKey[];

/** The page's story so far: one of each rule, Salesforce trusted most. */
export const DEFAULT_RULES: Rules = {
  company_name: "source_priority",
  domain: "recency",
  phone_e164: "most_common",
  address: "completeness",
};
export const DEFAULT_TRUST: Trust = ["salesforce", "csv", "api"];

export type Candidate = {
  source: MeridianSourceKey;
  /** The cleaned value the rules rank. */
  value: string;
  /** What the golden record would show if this record won. */
  shown: string;
  updated: string;
  /** 1 is trusted most. */
  rank: number;
  /** How many of the three hold the same cleaned value. */
  count: number;
};

export type Decision = {
  field: FieldKey;
  rule: RuleKey;
  chain: readonly RuleKey[];
  /** Best first, by the chain. */
  ranked: readonly Candidate[];
  winner: Candidate;
  /** Every source whose record shows the winning value as the golden record does. */
  held: readonly MeridianSourceKey[];
  /** The first rule in the chain that put the winning value ahead. */
  decidedBy: RuleKey;
};

export function chainOf(rule: RuleKey): RuleKey[] {
  return rule === "source_priority" ? ["source_priority"] : [rule, "source_priority"];
}

/** One rule's ordering, as its ORDER BY term: negative puts `a` first. */
function compare(rule: RuleKey, a: Candidate, b: Candidate): number {
  switch (rule) {
    case "recency":
      return b.updated.localeCompare(a.updated);
    case "most_common":
      return b.count - a.count;
    case "completeness": {
      const present = Number(b.value !== "") - Number(a.value !== "");
      return present !== 0 ? present : b.value.length - a.value.length;
    }
    case "source_priority":
      return a.rank - b.rank;
  }
}

export function candidatesFor(field: FieldKey, trust: Trust): Candidate[] {
  const { ranked, shown } = fieldOf(field);
  const values = MERIDIAN_SOURCES.map((source) => source.clean[ranked]);
  return MERIDIAN_SOURCES.map((source) => ({
    source: source.key,
    value: source.clean[ranked],
    shown: source[shown][ranked],
    updated: source.updated,
    rank: trust.indexOf(source.key) + 1,
    count: values.filter((value) => value === source.clean[ranked]).length,
  }));
}

export function decide(field: FieldKey, rule: RuleKey, trust: Trust): Decision {
  const chain = chainOf(rule);
  const ranked = [...candidatesFor(field, trust)].sort((a, b) => {
    for (const step of chain) {
      const order = compare(step, a, b);
      if (order !== 0) return order;
    }
    return a.source.localeCompare(b.source);
  });
  const [winner] = ranked;
  if (!winner) throw new Error("no candidates");
  // What decided the value on the record is the first rule that put it ahead
  // of the best record showing something else; records showing the same
  // value only decide whose it is credited to.
  const rival = ranked.find((candidate) => candidate.shown !== winner.shown);
  const decidedBy =
    (rival && chain.find((step) => compare(step, winner, rival) < 0)) ?? chain[0] ?? rule;
  return {
    field,
    rule,
    chain,
    ranked,
    winner,
    held: ranked.filter((c) => c.shown === winner.shown).map((c) => c.source),
    decidedBy,
  };
}

export function decideAll(rules: Rules, trust: Trust): Decision[] {
  return FIELDS.map((field) => decide(field.key, rules[field.key], trust));
}

/* ── Words ────────────────────────────────────────────────────────────── */

const DATE = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "long", timeZone: "UTC" });
function onDate(iso: string): string {
  return DATE.format(new Date(`${iso}T00:00:00Z`));
}

const COUNT_WORD = ["no", "one", "two", "all three"] as const;

/** Why the value won, in words, from the visitor's own choices. */
export function explain(decision: Decision): string {
  const { winner, rule, decidedBy } = decision;
  const label = sourceOf(winner.source).label;
  const name = fieldOf(decision.field).label.toLowerCase();
  const tie = decidedBy !== rule;
  const lead = (() => {
    switch (rule) {
      case "recency":
        return `${label} changed most recently, on ${onDate(winner.updated)}`;
      case "most_common":
        return winner.count === MERIDIAN_SOURCES.length
          ? `All three hold the same ${name} once cleaned`
          : `${capitalise(COUNT_WORD[winner.count] ?? "")} of the three hold this ${name} once cleaned`;
      case "completeness":
        return tie
          ? `The ${name}s are equally complete once cleaned`
          : decision.field === "address"
            ? `${label} has the most complete address, and its parts come together from that one record`
            : `${label}'s ${name} is the most complete once cleaned`;
      case "source_priority":
        return `You put ${label} first`;
    }
  })();
  if (tie) return `${lead}, so the tie goes to the source you trust most: ${label}.`;
  return `${lead}, so ${rule === "source_priority" || rule === "recency" ? `its ${name}` : "it"} wins.`;
}

function capitalise(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** The rule line on the golden record: what chose the value, tie included. */
export function provenance(decision: Decision): string {
  const from = sourceOf(decision.winner.source).label;
  const by =
    decision.decidedBy === decision.rule
      ? ruleOf(decision.rule).phrase
      : `${ruleOf(decision.rule).phrase}, tie to trust`;
  return `from ${from} · ${by}`;
}

/* ── The API call ─────────────────────────────────────────────────────── */

/** The operation that takes a new config version, and the one that publishes it. */
export const CONFIG_CALLS = {
  draft: { method: "POST", operation: "/v1/orgs/{org}/datasets/{ds}/config/versions" },
  publish: {
    method: "POST",
    operation: "/v1/orgs/{org}/datasets/{ds}/config/versions/{version}/publish",
  },
} as const;

export type ConfigLine = { text: string; changed: boolean; elided: boolean };

/**
 * The configuration the choices are, in the product's YAML: each source's
 * `priority_rank` (1 is trusted most) and the `survivorship` block. What the
 * choices do not touch (each source's columns, the matching rules) is elided
 * as `…`, because a config version is the whole document. A line differing
 * from the page's own rules is marked changed.
 */
export function configLines(rules: Rules, trust: Trust): ConfigLine[] {
  const build = (r: Rules, t: Trust): { text: string; elided: boolean }[] => [
    { text: "entity_type: account", elided: false },
    { text: "sources:", elided: false },
    ...t.flatMap((key, index) => [
      { text: `  ${SOURCE_TOKEN[key]}:`, elided: false },
      { text: `    priority_rank: ${String(index + 1)}`, elided: false },
      { text: "    …", elided: true },
    ]),
    { text: "survivorship:", elided: false },
    ...FIELDS.map((field) => ({
      text: `  ${field.key}: [${chainOf(r[field.key]).join(", ")}]`,
      elided: false,
    })),
    { text: "…", elided: true },
  ];
  const before = build(DEFAULT_RULES, DEFAULT_TRUST);
  return build(rules, trust).map((line, index) => ({
    ...line,
    changed: !line.elided && before[index]?.text !== line.text,
  }));
}

/** What a change did to the golden record, for the status line. */
export function describeChange(
  what: string,
  before: readonly Decision[],
  after: readonly Decision[],
): string {
  const moved = after.filter((decision, index) => {
    const was = before[index];
    return (
      was !== undefined &&
      (was.winner.shown !== decision.winner.shown || was.winner.source !== decision.winner.source)
    );
  });
  if (moved.length === 0) return `${what} The golden record is unchanged.`;
  const said = moved.map(
    (decision) =>
      `${fieldOf(decision.field).label} is now ${decision.winner.shown}, from ${sourceOf(decision.winner.source).label}`,
  );
  return `${what} ${said.join("; ")}.`;
}

/* ── A suggestion, when there is one (#1617) ───────────────────────────── */

export type RuleChange = { field: FieldKey; from: RuleKey; to: RuleKey };

/** What applying `proposed` over `current` would change, field by field. */
export function diffRules(current: Rules, proposed: Rules): RuleChange[] {
  return FIELDS.filter((field) => current[field.key] !== proposed[field.key]).map((field) => ({
    field: field.key,
    from: current[field.key],
    to: proposed[field.key],
  }));
}

/** Move a source one place up (-1) or down (+1) the trust order. */
export function moveSource(trust: Trust, source: MeridianSourceKey, by: -1 | 1): Trust {
  const from = trust.indexOf(source);
  const to = from + by;
  if (from < 0 || to < 0 || to >= trust.length) return trust;
  const next = [...trust];
  next.splice(from, 1);
  next.splice(to, 0, source);
  return next;
}

/** Put a source at a position, the drag's drop. */
export function placeSource(trust: Trust, source: MeridianSourceKey, index: number): Trust {
  const rest = trust.filter((key) => key !== source);
  const at = Math.max(0, Math.min(index, rest.length));
  return [...rest.slice(0, at), source, ...rest.slice(at)];
}

export const GOLDEN = { entity: MERIDIAN_ENTITY, name: MERIDIAN_NAME } as const;
