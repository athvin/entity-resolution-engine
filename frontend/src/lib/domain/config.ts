import { parseDocument, type Document } from "yaml";

/**
 * The config studio's engine-facing seam: read the structured view out of a
 * tenant config document and apply the studio's edits back onto it, preserving
 * every untouched byte (comments, ordering, the operator-only blocks).
 *
 * The server stays authoritative for validation and tier classification; the
 * client mirror below only powers the "this will cost a ⟨tier⟩ rebuild" label
 * before publish.
 */

export interface Thresholds {
  auto_merge: number;
  review_low: number;
}

export interface BlockingRule {
  key_type: string;
  expr: string;
}

export interface ComparisonSpec {
  levels: string[];
  tf: boolean;
}

export type ReplacementDictionaries = Record<string, Record<string, string>>;
export type ConfigTransforms = Record<string, Record<string, unknown>[]>;

export interface ConfigView {
  tenant: string | null;
  /** The tenant's entity type; "person" when the config omits `entity_type`. */
  entityType: "person" | "account";
  thresholds: Thresholds | null;
  survivorship: Record<string, string[]>;
  blocking: BlockingRule[];
  comparisons: Record<string, ComparisonSpec>;
  replacementDictionaries: ReplacementDictionaries;
  transforms: ConfigTransforms;
  sources: string[];
  /** Each source's `priority_rank` — the trust order `source_priority`
   *  survivorship reads, lowest first (#1616). A source with no readable rank
   *  is left out rather than guessed. */
  sourceRanks: Record<string, number>;
  /** Each source's mapping, canonical attribute -> delivered column, as the
   *  document declares it (#1615). */
  sourceColumns: Record<string, Record<string, string>>;
  /** Columns borrowed from a related record (E11a), by the names a blocking
   *  expr or comparison would use. Real columns by the time the engine scores,
   *  so the editor must treat them as such — otherwise declaring a feature and
   *  then using it warns, which is the whole feature. */
  derivedColumns: string[];
}

/** Survivorship rules the engine knows; the pill palette. */
export const SURVIVORSHIP_RULES = [
  "validated",
  "source_priority",
  "recency",
  "frequency",
  "completeness",
  "most_common",
  "longest",
  "shortest",
  "numeric_max",
  "numeric_min",
] as const;

const RULE_PHRASES: Readonly<Record<string, string>> = {
  validated: "a validated value",
  source_priority: "the source you trust most",
  recency: "the most recent value",
  most_recent: "the most recent value",
  frequency: "the most common value",
  most_common: "the most common value",
  completeness: "the most complete value",
  most_complete: "the most complete value",
  longest: "the longest value",
  shortest: "the shortest value",
  numeric_max: "the largest value",
  numeric_min: "the smallest value",
};

/**
 * Why a golden value won, in the words the marketing site uses ("the source
 * you trust most"), for a rule name as the lake recorded it.
 *
 * Returns `null` for a rule this list does not know. The caller then shows the
 * rule's own name and nothing else: a made-up explanation for an unknown rule
 * would be a claim about survivorship nobody checked.
 */
export function survivorshipPhrase(rule: string): string | null {
  return RULE_PHRASES[rule] ?? null;
}

/** The one parameterized survivorship rule: `prioritized:<v1|v2|...>` (ranked
 * value list, earlier = higher priority). Mirrors `jaro_winkler:<T>`. */
export const PRIORITIZED_PREFIX = "prioritized:";

/** Whether a token is a valid survivorship rule the editor can render. */
export function isSurvivorshipRule(token: string): boolean {
  if ((SURVIVORSHIP_RULES as readonly string[]).includes(token)) return true;
  if (!token.startsWith(PRIORITIZED_PREFIX)) return false;
  return token.slice(PRIORITIZED_PREFIX.length).length > 0;
}

/** The engine's non-parametric comparison level tokens (S4.3.1). */
export const COMPARISON_LEVELS = [
  "exact",
  "username_exact",
  "variant_match",
  "dob_same_year_month",
] as const;

/** The one parameterized level: `jaro_winkler:<T>` with 0 < T <= 1. */
export const JARO_PREFIX = "jaro_winkler:";

/** The implicit-null level token; always rendered last, never reordered. */
export const NULL_LEVEL = "null";

/** Whether one level token is in the engine's S4.3.1 vocabulary. */
export function isComparisonLevel(token: string): boolean {
  if (token === NULL_LEVEL) return true;
  if ((COMPARISON_LEVELS as readonly string[]).includes(token)) return true;
  if (!token.startsWith(JARO_PREFIX)) return false;
  const threshold = Number(token.slice(JARO_PREFIX.length));
  return Number.isFinite(threshold) && threshold > 0 && threshold <= 1;
}

/** The standardized columns a blocking expr or comparison may reference. */
export const MATCHING_COLUMNS = [
  "given_name",
  "family_name",
  "name_variants",
  "email",
  "email_valid",
  "phone_e164",
  "phone_valid",
  "addr_number",
  "addr_street",
  "addr_unit",
  "addr_city",
  "addr_region",
  "addr_postal",
  "birth_date",
] as const;

const SQL_WORDS = new Set([
  "and",
  "as",
  "between",
  "case",
  "distinct",
  "else",
  "end",
  "false",
  "in",
  "is",
  "like",
  "not",
  "null",
  "or",
  "then",
  "true",
  "when",
]);

/**
 * Advisory client-side checks on one blocking rule. The server's 422 with a
 * JSON pointer stays authoritative; these exist so the obvious mistakes never
 * leave the editor.
 */
export function blockingWarnings(
  rule: BlockingRule,
  derivedColumns: readonly string[] = [],
): string[] {
  const warnings: string[] = [];
  if (!rule.key_type.trim()) warnings.push("key_type is empty");
  if (!rule.expr.trim()) {
    warnings.push("expr is empty");
    return warnings;
  }
  let depth = 0;
  for (const char of rule.expr) {
    if (char === "(") depth += 1;
    if (char === ")") depth -= 1;
    if (depth < 0) break;
  }
  if (depth !== 0) warnings.push("parentheses are unbalanced");
  const identifiers = rule.expr.replaceAll(/'[^']*'/g, " ").match(/[A-Za-z_][A-Za-z0-9_]*/g);
  const columns = (identifiers ?? []).filter((word) => !SQL_WORDS.has(word.toLowerCase()));
  // Borrowed columns count as known: they are real columns by the time the
  // engine scores, and the publish gate adds them to its valid set for the
  // same reason. Defaulted to empty so every existing caller is unchanged.
  const known = [...MATCHING_COLUMNS, ...derivedColumns] as readonly string[];
  if (columns.length > 0 && !columns.some((word) => known.includes(word))) {
    warnings.push("expr references no known standardized column");
  }
  return warnings;
}

export function parseConfig(yamlText: string): ConfigView {
  const doc = parseDocument(yamlText);
  const json: unknown = doc.toJS();
  const root = typeof json === "object" && json !== null ? (json as Record<string, unknown>) : {};

  const thresholdsRaw = root.thresholds as { auto_merge?: unknown; review_low?: unknown } | null;
  const thresholds =
    thresholdsRaw &&
    typeof thresholdsRaw.auto_merge === "number" &&
    typeof thresholdsRaw.review_low === "number"
      ? { auto_merge: thresholdsRaw.auto_merge, review_low: thresholdsRaw.review_low }
      : null;

  const survivorship: Record<string, string[]> = {};
  if (typeof root.survivorship === "object" && root.survivorship !== null) {
    for (const [attribute, chain] of Object.entries(root.survivorship)) {
      if (Array.isArray(chain)) survivorship[attribute] = chain.map(String);
    }
  }

  const blocking: BlockingRule[] = Array.isArray(root.blocking)
    ? root.blocking
        .filter(
          (rule): rule is { key_type: unknown; expr: unknown } =>
            typeof rule === "object" && rule !== null,
        )
        .map((rule) => ({ key_type: String(rule.key_type), expr: String(rule.expr) }))
    : [];

  const comparisons: Record<string, ComparisonSpec> = {};
  if (typeof root.comparisons === "object" && root.comparisons !== null) {
    for (const [column, spec] of Object.entries(root.comparisons)) {
      if (
        typeof spec === "object" &&
        spec !== null &&
        Array.isArray((spec as { levels?: unknown }).levels)
      ) {
        comparisons[column] = {
          levels: (spec as { levels: unknown[] }).levels.map((level) =>
            level === null
              ? "null"
              : typeof level === "string" || typeof level === "number"
                ? String(level)
                : JSON.stringify(level),
          ),
          tf: Boolean((spec as { tf?: unknown }).tf),
        };
      }
    }
  }

  const sources =
    typeof root.sources === "object" && root.sources !== null ? Object.keys(root.sources) : [];
  const sourceRanks: Record<string, number> = {};
  if (typeof root.sources === "object" && root.sources !== null) {
    for (const [name, spec] of Object.entries(root.sources as Record<string, unknown>)) {
      const rank = (spec as { priority_rank?: unknown } | null)?.priority_rank;
      if (typeof rank === "number") sourceRanks[name] = rank;
    }
  }
  const sourceColumns: Record<string, Record<string, string>> = {};
  if (typeof root.sources === "object" && root.sources !== null) {
    for (const [name, spec] of Object.entries(root.sources as Record<string, unknown>)) {
      const columns = (spec as { columns?: unknown } | null)?.columns;
      if (typeof columns !== "object" || columns === null) continue;
      sourceColumns[name] = Object.fromEntries(
        Object.entries(columns as Record<string, unknown>).filter(
          (entry): entry is [string, string] => typeof entry[1] === "string",
        ),
      );
    }
  }

  // E11a: `features.related[].prefix` + each borrowed attribute, which is the
  // naming rule the server's `RelatedFeature::column_for` uses. Derived rather
  // than read from a separate list, so the two cannot disagree about what a
  // borrowed column is called.
  const derivedColumns: string[] = [];
  const features = root.features as { related?: unknown } | null;
  if (features !== null && typeof features === "object" && Array.isArray(features.related)) {
    for (const entry of features.related) {
      if (typeof entry !== "object" || entry === null) continue;
      const { prefix, attributes } = entry as { prefix?: unknown; attributes?: unknown };
      if (typeof prefix !== "string" || !Array.isArray(attributes)) continue;
      for (const attribute of attributes) {
        derivedColumns.push(`${prefix}_${String(attribute)}`);
      }
    }
  }

  return {
    tenant: typeof root.tenant === "string" ? root.tenant : null,
    entityType: root.entity_type === "account" ? "account" : "person",
    thresholds,
    survivorship,
    blocking,
    comparisons,
    replacementDictionaries: readReplacementDictionaries(root.replacement_dictionaries),
    transforms: readTransforms(root.transforms),
    sources,
    sourceRanks,
    sourceColumns,
    derivedColumns,
  };
}

function readReplacementDictionaries(value: unknown): ReplacementDictionaries {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
  return Object.fromEntries(
    Object.entries(value as Record<string, unknown>).flatMap(([name, entries]) => {
      if (typeof entries !== "object" || entries === null || Array.isArray(entries)) return [];
      const mappings = Object.entries(entries).filter(
        (entry): entry is [string, string] => typeof entry[1] === "string",
      );
      return [[name, Object.fromEntries(mappings)]];
    }),
  );
}

function readTransforms(value: unknown): ConfigTransforms {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
  return Object.fromEntries(
    Object.entries(value).flatMap(([attribute, rules]) =>
      Array.isArray(rules)
        ? [
            [
              attribute,
              rules.filter(
                (rule): rule is Record<string, unknown> =>
                  typeof rule === "object" && rule !== null && !Array.isArray(rule),
              ),
            ],
          ]
        : [],
    ),
  );
}

export interface StudioEdits {
  thresholds?: Thresholds;
  survivorship?: Record<string, string[]>;
  blocking?: BlockingRule[];
  comparisons?: Record<string, ComparisonSpec>;
  replacementDictionaries?: ReplacementDictionaries;
  transforms?: ConfigTransforms;
  /** Source -> new `priority_rank`; only the sources whose rank moved. */
  sourcePriority?: Record<string, number>;
}

/** Apply the studio's edits onto the document, byte-preserving everything else.
 * A section absent from `edits` is never touched — the studio passes only what
 * actually changed, so an untouched block cannot cost its rebuild tier. */
export function applyEdits(yamlText: string, edits: StudioEdits): string {
  const doc: Document = parseDocument(yamlText);
  if (edits.thresholds) {
    doc.setIn(["thresholds", "auto_merge"], edits.thresholds.auto_merge);
    doc.setIn(["thresholds", "review_low"], edits.thresholds.review_low);
  }
  if (edits.survivorship) {
    for (const [attribute, chain] of Object.entries(edits.survivorship)) {
      const node = doc.createNode(chain);
      // Keep the config's one-line list style for survivorship chains.
      (node as { flow?: boolean }).flow = true;
      doc.setIn(["survivorship", attribute], node);
    }
  }
  if (edits.blocking) {
    doc.setIn(
      ["blocking"],
      doc.createNode(edits.blocking.map((rule) => ({ key_type: rule.key_type, expr: rule.expr }))),
    );
  }
  if (edits.comparisons) {
    for (const [column, spec] of Object.entries(edits.comparisons)) {
      const levels = doc.createNode(
        // "null" is the editor's spelling of the YAML null token.
        spec.levels.map((level) => (level === NULL_LEVEL ? null : level)),
      );
      (levels as { flow?: boolean }).flow = true;
      doc.setIn(["comparisons", column, "levels"], levels);
      doc.setIn(["comparisons", column, "tf"], spec.tf);
    }
  }
  if (edits.replacementDictionaries) {
    if (Object.keys(edits.replacementDictionaries).length === 0)
      doc.delete("replacement_dictionaries");
    else doc.setIn(["replacement_dictionaries"], doc.createNode(edits.replacementDictionaries));
  }
  if (edits.transforms) {
    if (Object.keys(edits.transforms).length === 0) doc.delete("transforms");
    else doc.setIn(["transforms"], doc.createNode(edits.transforms));
  }
  if (edits.sourcePriority) {
    for (const [name, rank] of Object.entries(edits.sourcePriority)) {
      // Only a source the document already declares: a rank for a source that
      // is not there would create a half-written `sources.<name>` block.
      if (doc.getIn(["sources", name]) !== undefined) {
        doc.setIn(["sources", name, "priority_rank"], rank);
      }
    }
  }
  return doc.toString();
}

/** Sources in trust order — lowest `priority_rank` first, the one
 * `source_priority` survivorship prefers — name as the tie-break. */
export function trustOrder(ranks: Record<string, number>): string[] {
  return Object.keys(ranks).sort((a, b) => (ranks[a] ?? 0) - (ranks[b] ?? 0) || a.localeCompare(b));
}

/**
 * Move one source a place up (more trusted) or down in the trust order.
 *
 * The document's own rank VALUES are kept and only reassigned, so a config
 * ranked 10/20/30 stays 10/20/30 after a reorder: the edit is the order, and
 * rewriting every rank would show as a change to sources nobody moved.
 */
export function moveSourceTrust(
  ranks: Record<string, number>,
  source: string,
  delta: -1 | 1,
): Record<string, number> {
  const order = trustOrder(ranks);
  const from = order.indexOf(source);
  const to = from + delta;
  if (from < 0 || to < 0 || to >= order.length) return ranks;
  const values = order.map((name) => ranks[name] ?? 0);
  const [moved] = order.splice(from, 1);
  if (moved === undefined) return ranks;
  order.splice(to, 0, moved);
  return Object.fromEntries(order.map((name, i) => [name, values[i] ?? 0]));
}

/** The sources whose rank differs from the published one — the only ones an
 * edit should write. */
export function changedRanks(
  published: Record<string, number>,
  edited: Record<string, number>,
): Record<string, number> {
  return Object.fromEntries(
    Object.entries(edited).filter(([name, rank]) => published[name] !== rank),
  );
}

/** Append a new `sources.<name>` block (the wizard's commit step). */
export function addSourceBlock(
  yamlText: string,
  name: string,
  spec: Record<string, unknown>,
): string {
  const doc: Document = parseDocument(yamlText);
  if (doc.getIn(["sources", name]) !== undefined) {
    throw new Error(`source ${name} already exists in the config`);
  }
  doc.setIn(["sources", name], doc.createNode(spec));
  return doc.toString();
}

/** Client-side mirror of the server's tier table — display only, never enforced. */
export function tierForEdits(edits: StudioEdits): "A" | "B" | "C" | null {
  if (edits.replacementDictionaries || edits.transforms) return "C";
  if (edits.comparisons && Object.keys(edits.comparisons).length > 0) return "C";
  if (edits.blocking) return "B";
  // A source-trust reorder only re-elects golden values, so the server
  // classifies a `sources` change confined to `priority_rank` as tier A.
  if (edits.thresholds || edits.survivorship || edits.sourcePriority) return "A";
  return null;
}

/** The publish button's cost copy per tier — one spelling, tests pin it. */
export const TIER_COST_COPY: Record<"A" | "B" | "C", string> = {
  A: "tier A (re-band + re-assemble)",
  B: "tier B (match rebuild)",
  C: "tier C (retrain + full rebuild)",
};

export interface DiffLine {
  kind: "same" | "added" | "removed";
  text: string;
}

/** A minimal LCS line diff for version comparison (§7.18, client-side v1). */
export function diffLines(before: string, after: string): DiffLine[] {
  const a = before.split("\n");
  const b = after.split("\n");
  const at = (grid: number[][], i: number, j: number): number => grid[i]?.[j] ?? 0;
  const lcs: number[][] = Array.from({ length: a.length + 1 }, () =>
    new Array<number>(b.length + 1).fill(0),
  );
  for (let i = a.length - 1; i >= 0; i -= 1) {
    for (let j = b.length - 1; j >= 0; j -= 1) {
      const row = lcs[i];
      if (!row) continue;
      row[j] =
        a[i] === b[j] ? at(lcs, i + 1, j + 1) + 1 : Math.max(at(lcs, i + 1, j), at(lcs, i, j + 1));
    }
  }
  const out: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      out.push({ kind: "same", text: a[i] ?? "" });
      i += 1;
      j += 1;
    } else if (at(lcs, i + 1, j) >= at(lcs, i, j + 1)) {
      out.push({ kind: "removed", text: a[i] ?? "" });
      i += 1;
    } else {
      out.push({ kind: "added", text: b[j] ?? "" });
      j += 1;
    }
  }
  while (i < a.length) out.push({ kind: "removed", text: a[i++] ?? "" });
  while (j < b.length) out.push({ kind: "added", text: b[j++] ?? "" });
  return out;
}
