/**
 * /features/data-prep's desk as data: one partner's account list, delivered
 * as a CSV upload to the Accounts dataset, and everything the visitor's
 * cleanup rules make of it. Pure, so the desk (prep-desk.tsx) only draws and
 * times it, and a unit test holds every figure to the product.
 *
 * What is the product's own code here, and what mirrors it:
 * - **The rules are the transform builder's** (#1615). The operations, their
 *   labels and the add form's checks are `BUILDER_OPS` and `ruleFromForm`, a
 *   rule's words are `describeRule`, and the rules a profile offers are
 *   `suggestedRules` run over this file's findings.
 * - **The profile is the delivery profile's** (`dedupe-core::profile`, with
 *   the exact distinct counts every import takes). A blank cell is counted as
 *   blank, not as a value; the distinct count after case and spacing is
 *   `lower(trim(regexp_replace(v, '\s+', ' ')))`; the top ten values rank
 *   `n desc, value asc`, each with its share of the non-null rows.
 * - **The findings are `er-profile`'s column rules** (P001 to P008), at their
 *   thresholds and in their sentences. On this file two fire on the company
 *   name, one on the street and none on the phone. The grain rules speak about
 *   the record key and the mapping, never about one of these columns.
 * - **A rule's output mirrors `TransformRule::apply_sql`**, and a standardized
 *   value the account staging SQL (`phone_e164` for a phone in the US region;
 *   `lowercase_trim` then `null_semantics` for a company name or a street).
 *   The unit test pins the outputs a DuckDB run of that SQL produced.
 * - **The preview is `POST …/transforms/preview`'s** (`TransformPreview`): the
 *   distinct raw values `order by n desc, v nulls last`, each rule's step, the
 *   final value, the standardized column and the records behind each value.
 * - **What AI is sent is source analysis's** (`from_raw_profile` and
 *   `describe_values`, #1614): rates over the populated values, the `shapeOf`
 *   shapes of the most frequent values (four at most), how their letters are
 *   cased and how much is padded. Never a value. The answer is illustrative,
 *   in the product's shape and within the four operations its prompt allows.
 *
 * The file is fictional. Meridian Supply's rows carry the raw values its
 * Salesforce, CSV and API records carry on every other page (meridian.ts), and
 * the other companies are the home audit's and the mapping desk's. An account
 * has no email (#1675), so the file has none.
 */
import { DEMO_DATASETS } from "../demo/story-model";
import {
  BUILDER_OPS,
  describeRule,
  ruleFromForm,
  suggestedRules,
  type RuleSuggestion,
  type TransformRule,
} from "@/lib/domain/transform-rules";
import type { ColumnProfileRow, ProfileFindingRow, TopValue } from "@/lib/query/profile";
import type { TransformPreview } from "@/lib/query/transform-preview";
import { shapeOf } from "@/lib/schema-ai/redact";
import { MERIDIAN_SOURCES } from "./meridian";

/* ── The dataset, the source and its fields ─────────────────────────────── */

/** Home 03's Accounts dataset, which every desk on the site works in. */
export const DATASET = { name: DEMO_DATASETS[0].name, slug: "accounts" } as const;

/** The source: a partner's account list, uploaded as a CSV file. */
export const SOURCE = { name: "partners", file: "partners.csv", via: "CSV upload" } as const;

export type FieldKey = "company_name" | "phone" | "addr_street";

export type Field = {
  key: FieldKey;
  /** The attribute's name, as the app labels it. */
  label: string;
  /** The column the file delivers it in. */
  column: string;
  /** The standardized column the stage writes from it (`standardized_columns`). */
  standardized: string;
};

/** Three of the account attributes, in the product's order. */
export const FIELDS: readonly Field[] = [
  {
    key: "company_name",
    label: "Company",
    column: "Account Name",
    standardized: "company_name",
  },
  { key: "phone", label: "Phone", column: "Phone", standardized: "phone_e164" },
  { key: "addr_street", label: "Street", column: "Billing Street", standardized: "addr_street" },
];

export function fieldOf(key: FieldKey): Field {
  const field = FIELDS.find((candidate) => candidate.key === key);
  if (!field) throw new Error(`no field ${key}`);
  return field;
}

/* ── The file ────────────────────────────────────────────────────────────── */

export type FileRow = { id: string; cells: Readonly<Record<FieldKey, string>> };

const [SALESFORCE, CSV, API] = MERIDIAN_SOURCES;

function row(id: string, company: string, phone: string, street: string): FileRow {
  return { id, cells: { company_name: company, phone, addr_street: street } };
}

/**
 * Fifteen rows, six accounts. Meridian arrives four times, three of them
 * exactly as its other sources hold it; a blank cell is an empty string, the
 * way a CSV upload lands one. No value covers a fifth of a column, so the
 * profile's skew rule stays quiet, as it would on a file this size done right.
 */
export const ROWS: readonly FileRow[] = [
  row("P-101", SALESFORCE.raw.name, SALESFORCE.raw.phone, SALESFORCE.raw.address),
  row("P-102", SALESFORCE.raw.name, `${SALESFORCE.raw.phone} ext. 12`, "18 Mercer St"),
  row("P-103", CSV.raw.name, CSV.raw.phone, CSV.raw.address),
  row("P-104", API.raw.name, API.raw.phone, API.raw.address),
  row("P-105", "Wrenfield Pediatrics", "(503) 555-0187", "400 Alder Ave, Suite 2"),
  row("P-106", "Wrenfield Pediatrics", "503-555-0187", "400 Alder Avenue, Suite 2"),
  row("P-107", "WRENFIELD PEDIATRICS", "503.555.0187", "400 Alder Ave., Suite 2"),
  row("P-108", "Wrenfield Family Dental", "(503) 555-0187", "400 Alder Ave, Suite 5"),
  row("P-109", "Fennick & Rowe Interiors", "503-555-0163", "61 Pine St"),
  row("P-110", "Fennick & Rowe Interiors", "503.555.0163", "61 Pine Street"),
  row("P-111", "Kestrel Fasteners", "(206) 555-0118", "2200 Harbor Ave SW"),
  row("P-112", "Kestrel Fasteners", "206-555-0118 x31", "2200 Harbor Ave SW"),
  row("P-113", "KESTREL FASTENERS", "206.555.0118", "2200 HARBOR AVE SW"),
  row("P-114", "Not provided", "(312) 555-0126", "77 W Lake St."),
  row("P-115", "Not provided", "", "77 W Lake Street"),
];

function columnValues(field: FieldKey): string[] {
  return ROWS.map((entry) => entry.cells[field]);
}

/* ── DuckDB's string functions, as the SQL uses them ─────────────────────── */

/**
 * A string's characters as Rust's `chars()` and DuckDB's `substr` count them:
 * Unicode code points, not UTF-16 units and not grapheme clusters.
 */
function codePoints(value: string): string[] {
  return Array.from(value);
}

/** A rule's text parameter; absent is empty, as serde's default makes it. */
function param(rule: TransformRule, key: string): string {
  const value = rule[key];
  return typeof value === "string" ? value : typeof value === "number" ? String(value) : "";
}

/** DuckDB's `trim`: spaces only, never tabs or other whitespace. */
export function trimSpaces(value: string): string {
  return value.replace(/^ +| +$/g, "");
}

/** RE2's `\s`, which is ASCII whitespace without `\v`. */
const RE2_SPACE = /[\t\n\f\r ]+/g;

/**
 * Whether DuckDB's `try_cast` of a trimmed value succeeds, as patterns. They
 * agree with DuckDB on every value in this file (the unit test pins the
 * counts a DuckDB run produced); they are not a general cast.
 */
const CASTS = {
  bigint: /^[+-]?[0-9]+$/,
  double: /^[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?$/,
  date: /^[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}$/,
  timestamp: /^[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}[ T][0-9]{1,2}:[0-9]{2}/,
  boolean: /^(true|false|t|f|1|0)$/i,
} as const;

/* ── The profile ─────────────────────────────────────────────────────────── */

/** The fields of a `column_profile` row the desk shows or the rules read. */
export type ColumnShape = Pick<
  ColumnProfileRow,
  | "column_name"
  | "row_count"
  | "non_null_count"
  | "blank_count"
  | "distinct_exact"
  | "distinct_normalized"
  | "len_avg"
  | "len_max"
  | "cast_bigint"
  | "cast_double"
  | "cast_date"
  | "cast_timestamp"
  | "cast_boolean"
> & { top_values: TopValue[] };

/** The delivery profile keeps ten top values per column (`er-cli` `TOP_K`). */
export const TOP_K = 10;

/** By count, then by value in byte order, as `order by n desc, value asc`. */
function byFrequency(a: [string, number], b: [string, number]): number {
  if (a[1] !== b[1]) return b[1] - a[1];
  return a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0;
}

function counted(values: readonly string[]): [string, number][] {
  const counts = new Map<string, number>();
  for (const value of values) counts.set(value, (counts.get(value) ?? 0) + 1);
  return [...counts.entries()].sort(byFrequency);
}

function shapeOfColumn(field: Field): ColumnShape {
  const values = columnValues(field.key);
  const trimmed = values.map(trimSpaces);
  const lengths = trimmed.map((value) => codePoints(value).length);
  const cast = (pattern: RegExp) => trimmed.filter((value) => pattern.test(value)).length;
  const nonNull = values.length;
  return {
    column_name: field.column,
    row_count: values.length,
    non_null_count: nonNull,
    blank_count: trimmed.filter((value) => value === "").length,
    distinct_exact: new Set(values).size,
    distinct_normalized: new Set(
      values.map((value) => trimSpaces(value.replace(RE2_SPACE, " ")).toLowerCase()),
    ).size,
    len_avg: nonNull === 0 ? null : lengths.reduce((sum, n) => sum + n, 0) / nonNull,
    len_max: nonNull === 0 ? null : Math.max(...lengths),
    cast_bigint: cast(CASTS.bigint),
    cast_double: cast(CASTS.double),
    cast_date: cast(CASTS.date),
    cast_timestamp: cast(CASTS.timestamp),
    cast_boolean: cast(CASTS.boolean),
    top_values: counted(values)
      .slice(0, TOP_K)
      .map(([value, count], index) => ({
        // An empty value is reported as a count, with no value (`ValueFrequency`).
        value: value === "" ? null : value,
        count,
        share: count / nonNull,
        rank: index + 1,
      })),
  };
}

const SHAPES: Readonly<Record<FieldKey, ColumnShape>> = {
  company_name: shapeOfColumn(fieldOf("company_name")),
  phone: shapeOfColumn(fieldOf("phone")),
  addr_street: shapeOfColumn(fieldOf("addr_street")),
};

export function profileOf(field: FieldKey): ColumnShape {
  return SHAPES[field];
}

/** Populated means present and not blank. */
export function populated(shape: ColumnShape): number {
  return shape.non_null_count - shape.blank_count;
}

/** The fill rate the app prints: populated over rows. */
export function fillRate(shape: ColumnShape): number {
  return shape.row_count === 0 ? 0 : populated(shape) / shape.row_count;
}

/* ── The findings: er-profile's column rules ─────────────────────────────── */

/**
 * A percentage as Rust's `{:.0}` prints it. The two differ only on an exact
 * half, which no figure on this desk lands on (the unit test checks).
 */
function pct(share: number): string {
  return (share * 100).toFixed(0);
}

/** `er-profile` P004's list, compared lower-cased and trimmed. */
const PLACEHOLDERS = [
  "n/a",
  "na",
  "null",
  "none",
  "nil",
  "unknown",
  "unspecified",
  "not provided",
  "no data",
  "-",
  "--",
  "?",
];

type Severity = ProfileFindingRow["severity"];

function finding(
  code: string,
  severity: Severity,
  column: string,
  message: string,
  detail: unknown,
): ProfileFindingRow {
  return { code, severity, column_name: column, message, detail, blocking: false };
}

/**
 * The column rules, in `COLUMN_RULES` order, each at its own threshold and in
 * its own words. Every rule a column could trip is here, so a finding that
 * does not appear is one the product would not report either.
 */
function findingsFor(shape: ColumnShape): ProfileFindingRow[] {
  const c = shape.column_name;
  const out: ProfileFindingRow[] = [];
  const filled = populated(shape);
  // P001: empty in every row.
  if (shape.row_count > 0 && filled === 0) {
    out.push(
      finding(
        "P001",
        "warning",
        c,
        `\`${c}\` is empty in all ${String(shape.row_count)} rows read (${String(shape.row_count - shape.non_null_count)} NULL, ${String(shape.blank_count)} blank) — nothing maps into it`,
        null,
      ),
    );
  }
  // P002: populated in fewer than half the rows.
  const fill = fillRate(shape);
  if (shape.row_count > 0 && filled > 0 && fill < 0.5) {
    out.push(
      finding(
        "P002",
        "warning",
        c,
        `\`${c}\` is ${pct(fill)}% populated (${String(filled)} of ${String(shape.row_count)} rows), so a blocking key on it cannot reach ${pct(1 - fill * fill)}% of the corpus's pairs`,
        null,
      ),
    );
  }
  // P003: one value covers a fifth of the column or more.
  const mode = shape.top_values.find((top) => top.rank === 1);
  if (mode && mode.share >= 0.2) {
    const pairs = Math.max(0, (mode.count * (mode.count - 1)) / 2);
    out.push(
      finding(
        "P003",
        "warning",
        c,
        `\`${c}\` is ${pct(mode.share)}% one value (${String(mode.count)} rows), which alone generates about ${String(Math.trunc(pairs))} pairs if the column is used as a blocking key`,
        null,
      ),
    );
  }
  // P004: placeholder values standing in for absence, at 1% or more.
  const hits = shape.top_values.filter(
    (top): top is TopValue & { value: string } =>
      top.value !== null &&
      PLACEHOLDERS.includes(top.value.trim().toLowerCase()) &&
      top.share >= 0.01,
  );
  if (hits.length > 0) {
    const named = hits.map((hit) => `\`${hit.value}\` (${pct(hit.share)}%)`).join(", ");
    out.push(
      finding(
        "P004",
        "error",
        c,
        `\`${c}\` holds placeholder values standing in for absence: ${named} — these compare EQUAL to each other, so map them to NULL at standardization`,
        {
          placeholders: hits.map((hit) => ({
            value: hit.value,
            count: hit.count,
            share: hit.share,
          })),
          threshold: 0.01,
        },
      ),
    );
  }
  // P005: a tenth or more of the distinct values collapse under case and spacing.
  const exact = shape.distinct_exact;
  const normalized = shape.distinct_normalized;
  if (exact !== null && normalized !== null && exact > 0 && normalized < exact) {
    const collapsed = exact - normalized;
    const share = collapsed / exact;
    if (share >= 0.1) {
      out.push(
        finding(
          "P005",
          "warning",
          c,
          `\`${c}\` has ${String(exact)} distinct values but only ${String(normalized)} once case and spacing are normalized — ${String(collapsed)} (${pct(share)}%) are variants of another, and an exact-match key puts them in different blocks`,
          {
            distinct_exact: exact,
            distinct_normalized: normalized,
            collapsed,
            collapsed_share: share,
          },
        ),
      );
    }
  }
  // P006: text that almost always parses as one type.
  if (shape.non_null_count > 0) {
    const typed = (
      [
        ["date", shape.cast_date],
        ["timestamp", shape.cast_timestamp],
        ["integer", shape.cast_bigint],
        ["number", shape.cast_double],
      ] as const
    ).find(([, count]) => count / shape.non_null_count >= 0.99);
    if (typed) {
      const [kind, count] = typed;
      out.push(
        finding(
          "P006",
          "info",
          c,
          `\`${c}\` is text, but ${String(count)} of ${String(shape.non_null_count)} values parse as a ${kind} — string equality on ${kind}s treats different spellings of the same value as different values`,
          null,
        ),
      );
    }
  }
  // P007: one distinct value.
  if (filled > 0 && exact === 1) {
    out.push(
      finding(
        "P007",
        "warning",
        c,
        `\`${c}\` holds a single distinct value across ${String(filled)} populated rows — as a blocking key it is the full cartesian product, as a comparison it discriminates nothing`,
        null,
      ),
    );
  }
  // P008: nearly unique, and so probably an identifier that collides.
  if (exact !== null && shape.non_null_count > 0 && exact !== shape.non_null_count) {
    const ratio = exact / shape.non_null_count;
    if (ratio >= 0.99) {
      out.push(
        finding(
          "P008",
          "error",
          c,
          `\`${c}\` looks like an identifier (${String(exact)} distinct over ${String(shape.non_null_count)} rows) but is not unique — ${String(shape.non_null_count - exact)} value(s) repeat, so rows collide`,
          null,
        ),
      );
    }
  }
  return out;
}

const FINDINGS: Readonly<Record<FieldKey, ProfileFindingRow[]>> = {
  company_name: findingsFor(SHAPES.company_name),
  phone: findingsFor(SHAPES.phone),
  addr_street: findingsFor(SHAPES.addr_street),
};

export function findingsOf(field: FieldKey): ProfileFindingRow[] {
  return FINDINGS[field];
}

/** What each severity means, in the profile screen's words (`profile-findings.tsx`). */
export const SEVERITY_HEADING: Record<Severity, string> = {
  error: "will hurt matching if left as it is",
  warning: "worth a look before you train",
  info: "worth knowing",
};

/* ── The rules ───────────────────────────────────────────────────────────── */

/** The most rules the desk holds on one field: four slots, always drawn. */
export const MAX_RULES = 4;

const LOOKAROUND = "Pattern uses a look-around or a back-reference, which the engine refuses";
const NOT_A_PATTERN = "Pattern is not a regular expression";

/** The add form's longest errors, so its note can hold their room. */
export const FORM_ERRORS: readonly string[] = [LOOKAROUND, "From character must be a whole number"];

/** A pattern the engine's regular-expression library (RE2) would refuse. */
const NOT_RE2 = /\(\?<?[=!]|\\[1-9]/;

/**
 * A rule from the add form: the builder's own `ruleFromForm`, plus the one
 * check this page needs and the product leaves to the engine, that a pattern
 * is one both RE2 and this page can run.
 */
export function buildRule(
  op: string,
  values: Record<string, string>,
): { rule: TransformRule } | { error: string } {
  const built = ruleFromForm(op, values);
  if ("error" in built) return built;
  if (built.rule.op === "regex_replace") {
    const pattern = String(built.rule.pattern);
    if (NOT_RE2.test(pattern)) {
      return { error: LOOKAROUND };
    }
    try {
      new RegExp(pattern, "g");
    } catch {
      return { error: NOT_A_PATTERN };
    }
  }
  return built;
}

function replaceAll(value: string, from: string, to: string): string {
  return from === "" ? value : value.split(from).join(to);
}

/** RE2's rewrite string: `\0`–`\9` name a group, `\\` is a backslash. */
function rewrite(replacement: string, match: RegExpExecArray): string {
  let out = "";
  for (let i = 0; i < replacement.length; i += 1) {
    const char = replacement.charAt(i);
    const next = replacement.charAt(i + 1);
    if (char === "\\" && /[0-9]/.test(next)) {
      out += match[Number(next)] ?? "";
      i += 1;
    } else if (char === "\\" && next === "\\") {
      out += "\\";
      i += 1;
    } else {
      out += char;
    }
  }
  return out;
}

/** `regexp_replace(value, pattern, replacement, 'g')`. */
function regexReplace(value: string, pattern: string, replacement: string): string {
  const re = new RegExp(pattern, "g");
  let out = "";
  let last = 0;
  for (let match = re.exec(value); match !== null; match = re.exec(value)) {
    out += value.slice(last, match.index) + rewrite(replacement, match);
    last = match.index + match[0].length;
    if (match[0].length === 0) re.lastIndex += 1;
  }
  return out + value.slice(last);
}

/**
 * One rule over one value, as `TransformRule::apply_sql` renders it. NULL in
 * gives NULL out, except `default`, which exists to replace it.
 */
export function applyRule(rule: TransformRule, value: string | null): string | null {
  if (value === null) return rule.op === "default" ? param(rule, "value") : null;
  switch (rule.op) {
    case "lower":
      return value.toLowerCase();
    case "upper":
      return value.toUpperCase();
    case "trim":
      return trimSpaces(value);
    case "replace":
      return replaceAll(value, param(rule, "from"), param(rule, "to"));
    case "regex_replace":
      return regexReplace(value, param(rule, "pattern"), param(rule, "replacement"));
    case "strip":
      return codePoints(param(rule, "chars")).reduce(
        (acc, char) => replaceAll(acc, char, ""),
        value,
      );
    case "substring": {
      const start = Number(rule.start);
      return codePoints(value)
        .slice(start - 1, start - 1 + Number(rule.length))
        .join("");
    }
    case "default": {
      const trimmed = trimSpaces(value);
      return trimmed === "" ? param(rule, "value") : trimmed;
    }
    case "dictionary": {
      const map = (rule.map ?? {}) as Record<string, string>;
      return Object.hasOwn(map, value) ? (map[value] ?? value) : value;
    }
    default:
      throw new Error(`the desk does not run ${String(rule.op)}`);
  }
}

/** Each rule's output, cumulatively: the preview's `steps`. */
export function stepsOf(rules: readonly TransformRule[], raw: string | null): (string | null)[] {
  const steps: (string | null)[] = [];
  let value = raw;
  for (const rule of rules) {
    value = applyRule(rule, value);
    steps.push(value);
  }
  return steps;
}

/** The S4.2 sentinel vocabulary `null_semantics` maps to NULL. */
const NULL_SENTINELS = ["", "null", "n/a", "-", "unknown"];

function lowercaseTrim(value: string | null): string | null {
  if (value === null) return null;
  const out = trimSpaces(value.normalize("NFC")).toLowerCase().normalize("NFC");
  return out === "" ? null : out;
}

function nullSemantics(value: string | null): string | null {
  if (value === null) return null;
  return NULL_SENTINELS.includes(trimSpaces(value).toLowerCase()) ? null : value;
}

/**
 * `phone_e164` for the US region: a value carrying `+` is taken as E.164 when
 * it has 7 to 15 digits; otherwise ten digits gain `+1`, and eleven starting
 * with 1 gain `+`. Anything else is NULL rather than a guess.
 */
function phoneE164(value: string | null): string | null {
  const present = nullSemantics(lowercaseTrim(value));
  if (present === null) return null;
  const digits = present.replace(/[^0-9]/g, "");
  if (present.startsWith("+")) {
    return digits.length >= 7 && digits.length <= 15 && !digits.startsWith("0")
      ? `+${digits}`
      : null;
  }
  if (digits.length === 10) return `+1${digits}`;
  if (digits.length === 11 && digits.startsWith("1")) return `+${digits}`;
  return null;
}

/** What the standardize stage writes from a field's final value. */
export function standardize(field: FieldKey, value: string | null): string | null {
  return field === "phone" ? phoneE164(value) : nullSemantics(lowercaseTrim(value));
}

/* ── The preview ─────────────────────────────────────────────────────────── */

/** How many distinct values the desk asks for: the whole visible table. */
export const SAMPLE = 10;

/** The lake snapshot the preview reports sampling. Provenance only. */
const SNAPSHOT = 42;

/**
 * `POST …/transforms/preview` for one field under `rules`: the source's
 * distinct raw values, most frequent first, each through every rule and the
 * stage. The response the product returns, field for field.
 */
export function previewOf(
  field: FieldKey,
  rules: readonly TransformRule[],
  sample = SAMPLE,
): TransformPreview {
  const spec = fieldOf(field);
  const counts = counted(columnValues(field));
  return {
    snapshot: SNAPSHOT,
    source: SOURCE.name,
    attribute: field,
    column: spec.column,
    rules: rules.map((rule) => ({ ...rule })),
    records: ROWS.length,
    distinct_values: counts.length,
    values: counts.slice(0, sample).map(([raw, records]) => {
      const steps = stepsOf(rules, raw);
      const finalValue = rules.length === 0 ? raw : (steps.at(-1) ?? null);
      return {
        raw,
        records,
        example_record_id: ROWS.find((entry) => entry.cells[field] === raw)?.id ?? "",
        steps,
        final_value: finalValue,
        standardized: [{ column: spec.standardized, value: standardize(field, finalValue) }],
      };
    }),
  };
}

/** The builder's sentence over its table (`transform-builder.tsx`). */
export function previewSummary(preview: TransformPreview): string {
  return `The ${String(preview.values.length)} most frequent of ${preview.distinct_values.toLocaleString("en-US")} distinct values in ${preview.column}, across ${preview.records.toLocaleString("en-US")} records.`;
}

/** The standardized value of each previewed value, in table order. */
function standardizedOf(preview: TransformPreview): (string | null)[] {
  return preview.values.map((value) => value.standardized[0]?.value ?? null);
}

/* ── What the rules did ──────────────────────────────────────────────────── */

export type Outcome = {
  /** Values in the table. */
  shown: number;
  /** Values whose final value differs from what was delivered. */
  changed: number;
  /** Values whose standardized value differs from the one with no rules. */
  standardizedChanged: number;
  /** Values that standardized to blank with no rules and now have a value. */
  nowRead: number;
  /** Values that had a standardized value with no rules and are now blank. */
  nowBlank: number;
  /** Distinct standardized values in the table, with no rules and now. */
  spellingsBefore: number;
  spellingsAfter: number;
};

function spellings(values: readonly (string | null)[]): number {
  return new Set(values.filter((value): value is string => value !== null)).size;
}

export function outcomeOf(field: FieldKey, rules: readonly TransformRule[]): Outcome {
  const before = standardizedOf(previewOf(field, []));
  const preview = previewOf(field, rules);
  const after = standardizedOf(preview);
  let standardizedChanged = 0;
  let nowRead = 0;
  let nowBlank = 0;
  after.forEach((value, index) => {
    const was = before[index] ?? null;
    if (value !== was) standardizedChanged += 1;
    if (was === null && value !== null) nowRead += 1;
    if (was !== null && value === null) nowBlank += 1;
  });
  return {
    shown: preview.values.length,
    changed: preview.values.filter((value) => value.final_value !== value.raw).length,
    standardizedChanged,
    nowRead,
    nowBlank,
    spellingsBefore: spellings(before),
    spellingsAfter: spellings(after),
  };
}

/** Whether a value's standardized result differs from the one with no rules. */
export function standardizedMoved(
  field: FieldKey,
  raw: string | null,
  now: string | null,
): boolean {
  return standardize(field, raw) !== now;
}

/* ── Suggestions ─────────────────────────────────────────────────────────── */

/** The rules the builder offers for a field: its own `suggestedRules`. */
export function suggestionsOf(field: FieldKey): RuleSuggestion[] {
  const spec = fieldOf(field);
  return suggestedRules(findingsOf(field), spec.column, field);
}

/** Whether `rules` already holds a suggestion's rules, in order and together. */
export function holds(rules: readonly TransformRule[], wanted: readonly TransformRule[]): boolean {
  if (wanted.length === 0 || wanted.length > rules.length) return false;
  const key = (rule: TransformRule) => JSON.stringify(rule);
  for (let start = 0; start + wanted.length <= rules.length; start += 1) {
    if (wanted.every((rule, offset) => key(rule) === key(rules[start + offset] ?? {}))) return true;
  }
  return false;
}

/* ── The add form ────────────────────────────────────────────────────────── */

/** The extension an account's phone field often carries, and the rule that drops it. */
export const EXTENSION_PATTERN = " *(ext\\.?|x) *[0-9]+$";

/**
 * What the add form opens on for each field, and what each operation's inputs
 * are filled with: a rule worth trying on that column, which the visitor can
 * change before adding. Keys are the builder's parameter keys.
 */
export const FORM_START: Readonly<
  Record<
    FieldKey,
    { op: string; values: Readonly<Record<string, Readonly<Record<string, string>>>> }
  >
> = {
  company_name: {
    op: "replace",
    values: {
      strip: { chars: "." },
      replace: { from: "&", to: "and" },
      regex_replace: { pattern: "\\s+", replacement: " " },
      substring: { start: "1", length: "20" },
      default: { value: "unknown" },
    },
  },
  phone: {
    op: "regex_replace",
    values: {
      strip: { chars: "()-. " },
      replace: { from: ".", to: "-" },
      regex_replace: { pattern: EXTENSION_PATTERN, replacement: "" },
      substring: { start: "1", length: "14" },
      default: { value: "unknown" },
    },
  },
  addr_street: {
    op: "replace",
    values: {
      strip: { chars: "." },
      replace: { from: "Avenue", to: "Ave" },
      regex_replace: { pattern: "\\bStreet\\b", replacement: "St" },
      substring: { start: "1", length: "20" },
      default: { value: "unknown" },
    },
  },
};

/** The inputs an operation opens with on a field. */
export function formValues(field: FieldKey, op: string): Record<string, string> {
  return { ...(FORM_START[field].values[op] ?? {}) };
}

export function opLabel(op: string): string {
  return BUILDER_OPS.find((candidate) => candidate.op === op)?.label ?? op;
}

/* ── AI ──────────────────────────────────────────────────────────────────── */

/** `er-server`'s `ratio`: a rate rounded to three decimals, or none. */
function ratio(part: number, whole: number): number | null {
  if (whole <= 0) return null;
  return Math.round(Math.min(1, Math.max(0, part / whole)) * 1000) / 1000;
}

function caseOf(value: string): "upper" | "lower" | "mixed" | null {
  const upper = /\p{Lu}/u.test(value);
  const lower = /\p{Ll}/u.test(value);
  if (upper && lower) return "mixed";
  if (upper) return "upper";
  if (lower) return "lower";
  return null;
}

/** One column as source analysis sends it (`er_ai::source_analysis::ColumnStats`). */
export type SentColumn = {
  name: string;
  fill_rate: number;
  distinct_ratio: number | null;
  shapes: string[];
  letter_case: string | null;
  padded_share: number | null;
  parses_as_integer: number | null;
  parses_as_number: number | null;
  parses_as_date: number | null;
  length_avg: number | null;
  length_max: number | null;
};

/** At most this many shapes per column reach the model (`SHAPES_PER_COLUMN`). */
export const SHAPES_PER_COLUMN = 4;

/**
 * What the model is told about a column: `from_raw_profile` over its profile.
 * Every field is a count, a rate or a shape; the values themselves stay here.
 */
export function sentFor(field: FieldKey): SentColumn {
  const shape = profileOf(field);
  const filled = populated(shape);
  const values = shape.top_values.filter(
    (top): top is TopValue & { value: string } => top.value !== null,
  );
  const shapes: string[] = [];
  for (const top of values) {
    const s = shapeOf(top.value);
    if (s !== "" && !shapes.includes(s) && shapes.length < SHAPES_PER_COLUMN) shapes.push(s);
  }
  const cases = values.map((top) => caseOf(top.value)).filter((c) => c !== null);
  const first = cases[0];
  const letterCase =
    first === undefined ? null : cases.every((c) => c === first) ? first : "varies";
  const total = values.reduce((sum, top) => sum + top.share, 0);
  const padded = values
    .filter((top) => top.value.trim() !== top.value)
    .reduce((sum, top) => sum + top.share, 0);
  return {
    name: shape.column_name,
    fill_rate: ratio(filled, shape.row_count) ?? 0,
    distinct_ratio: shape.distinct_exact === null ? null : ratio(shape.distinct_exact, filled),
    shapes,
    letter_case: letterCase,
    padded_share:
      total > 0 ? Math.round(Math.min(1, Math.max(0, padded / total)) * 100) / 100 : null,
    parses_as_integer: ratio(shape.cast_bigint, filled),
    parses_as_number: ratio(shape.cast_double, filled),
    parses_as_date: ratio(shape.cast_date, filled),
    length_avg: shape.len_avg === null ? null : Math.round(shape.len_avg * 10) / 10,
    length_max: shape.len_max,
  };
}

/** The operations the analysis prompt lets the model propose. */
export const AI_OPS = ["trim", "lower", "upper", "strip"] as const;

export type AiProposal = { attribute: FieldKey; rule: TransformRule; reason: string };

const STREET_SHAPES = sentFor("addr_street").shapes;
/** Two shapes the model sees that differ only by a full stop at the end. */
const DOTTED = STREET_SHAPES.find(
  (shape) => shape.endsWith(".") && STREET_SHAPES.includes(shape.slice(0, -1)),
);

/**
 * What the model proposes for this file: an attribute, a rule and a reason,
 * the product's `CleanupChoice`. Illustrative wording, kept to what the model
 * is shown. It omits what it is not sure of, as its prompt asks, so it says
 * nothing about the company name or the phone.
 */
export const AI_ANSWER: readonly AiProposal[] = [
  {
    attribute: "addr_street",
    rule: { op: "strip", chars: "." },
    reason: `Shapes ${String(DOTTED?.slice(0, -1))} and ${String(DOTTED)} differ only by a full stop at the end.`,
  },
];

/** The fields the answer leaves alone, in the product's order. */
export const AI_SILENT_ON: readonly Field[] = FIELDS.filter(
  (field) => !AI_ANSWER.some((proposal) => proposal.attribute === field.key),
);

/* ── The desk ────────────────────────────────────────────────────────────── */

type RuleSet = Readonly<Record<FieldKey, readonly TransformRule[]>>;

export type DeskState = {
  field: FieldKey;
  rules: RuleSet;
  /** Whether AI has answered. */
  asked: boolean;
  /** The last change, in words: the desk's status line. */
  said: string;
};

export type DeskAction =
  | { type: "field"; field: FieldKey }
  | { type: "add"; rule: TransformRule }
  | { type: "suggest"; id: string }
  | { type: "remove"; index: number }
  | { type: "move"; index: number; delta: -1 | 1 }
  | { type: "ask" }
  | { type: "adopt"; index: number }
  | { type: "reset" };

const NO_RULES: RuleSet = { company_name: [], phone: [], addr_street: [] };

const plural = (count: number, one: string, many = `${one}s`) =>
  `${String(count)} ${count === 1 ? one : many}`;

/** What a field holds, for the status line: one and many. */
const NOUN: Readonly<Record<FieldKey, [string, string]>> = {
  company_name: ["a name", "names"],
  phone: ["a phone number", "phone numbers"],
  addr_street: ["a street", "streets"],
};

/** What the field's rules do to the table, in a sentence or three. */
export function outcomeSentence(field: FieldKey, rules: readonly TransformRule[]): string {
  return describeOutcome(field, rules.length, outcomeOf(field, rules));
}

/** The sentence for an outcome, apart from how it was reached. */
function describeOutcome(field: FieldKey, ruleCount: number, o: Outcome): string {
  const { label } = fieldOf(field);
  const [one, many] = NOUN[field];
  if (ruleCount === 0) {
    const empty = standardizedOf(previewOf(field, [])).filter((value) => value === null).length;
    return empty > 0
      ? `No rules on ${label} yet, so each value is standardized as delivered: ${String(empty)} of the ${String(o.shown)} come out blank.`
      : `No rules on ${label} yet, so each value is standardized as delivered: the ${String(o.shown)} read ${String(o.spellingsBefore)} ways.`;
  }
  const out = [
    `${plural(ruleCount, "rule")} on ${label} ${ruleCount === 1 ? "changes" : "change"} ${String(o.changed)} of the ${String(o.shown)} values.`,
  ];
  if (o.standardizedChanged === 0) {
    out.push("No standardized value changes.");
    return out.join(" ");
  }
  if (o.nowRead > 0)
    out.push(
      `${String(o.nowRead)} that standardized to blank now ${o.nowRead === 1 ? `reads as ${one}` : `read as ${many}`}.`,
    );
  if (o.nowBlank > 0)
    out.push(
      `${String(o.nowBlank)} now ${o.nowBlank === 1 ? `standardizes to blank: no longer ${one}` : `standardize to blank: no longer ${many}`}.`,
    );
  if (o.spellingsAfter !== o.spellingsBefore)
    out.push(
      `Standardized, the ${String(o.shown)} read ${String(o.spellingsAfter)} ways instead of ${String(o.spellingsBefore)}.`,
    );
  if (out.length === 1)
    out.push(
      `${plural(o.standardizedChanged, "standardized value")} ${o.standardizedChanged === 1 ? "changes" : "change"}.`,
    );
  return out.join(" ");
}

function rulesOn(state: DeskState): readonly TransformRule[] {
  return state.rules[state.field];
}

function withRules(state: DeskState, next: readonly TransformRule[]): DeskState {
  return { ...state, rules: { ...state.rules, [state.field]: next } };
}

/** Whether a field has room for `count` more rules. */
export function roomFor(state: DeskState, count: number, field = state.field): boolean {
  return state.rules[field].length + count <= MAX_RULES;
}

function apply(state: DeskState, action: DeskAction): DeskState {
  const rules = rulesOn(state);
  switch (action.type) {
    case "field":
      return action.field === state.field ? state : { ...state, field: action.field };
    case "add":
      return roomFor(state, 1) ? withRules(state, [...rules, action.rule]) : state;
    case "suggest": {
      const suggestion = suggestionsOf(state.field).find((s) => s.id === action.id);
      if (!suggestion || holds(rules, suggestion.rules) || !roomFor(state, suggestion.rules.length))
        return state;
      return withRules(state, [...rules, ...suggestion.rules]);
    }
    case "remove":
      return action.index >= 0 && action.index < rules.length
        ? withRules(
            state,
            rules.filter((_, index) => index !== action.index),
          )
        : state;
    case "move": {
      const target = action.index + action.delta;
      if (action.index < 0 || action.index >= rules.length || target < 0 || target >= rules.length)
        return state;
      const next = [...rules];
      const [moved] = next.splice(action.index, 1);
      if (moved === undefined) return state;
      next.splice(target, 0, moved);
      return withRules(state, next);
    }
    case "ask":
      return state.asked ? state : { ...state, asked: true };
    case "adopt": {
      const proposal = AI_ANSWER[action.index];
      if (!state.asked || !proposal) return state;
      const onField = { ...state, field: proposal.attribute };
      if (holds(onField.rules[proposal.attribute], [proposal.rule]) || !roomFor(onField, 1))
        return state;
      return withRules(onField, [...onField.rules[proposal.attribute], proposal.rule]);
    }
    case "reset":
      return { ...BLANK, said: state.said };
  }
}

/** What the status line says after an action. */
function sayAfter(action: DeskAction, prev: DeskState, next: DeskState): string {
  const outcome = outcomeSentence(next.field, rulesOn(next));
  const { label, column } = fieldOf(next.field);
  switch (action.type) {
    case "field":
      return `${label}, mapped from ${column}. ${outcome}`;
    case "add":
      return `Added a rule to ${label}: ${opLabel(String(action.rule.op))}. ${outcome}`;
    case "suggest": {
      const suggestion = suggestionsOf(prev.field).find((s) => s.id === action.id);
      return `Added the suggested rule${(suggestion?.rules.length ?? 1) === 1 ? "" : "s"} to ${label}. ${outcome}`;
    }
    case "remove":
      return `Removed a rule from ${label}. ${outcome}`;
    case "move":
      return `Moved a rule on ${label} ${action.delta < 0 ? "earlier" : "later"}. ${outcome}`;
    case "ask":
      return `AI was sent each column's statistics and value shapes, and proposed ${plural(AI_ANSWER.length, "rule")}. Nothing is applied until you add it.`;
    case "adopt":
      return `Added AI's proposal to ${label}. ${outcome}`;
    case "reset":
      return `Back to the file as delivered. ${outcome}`;
  }
}

const BLANK: Omit<DeskState, "said"> = { field: "company_name", rules: NO_RULES, asked: false };

export const DESK_START: DeskState = {
  ...BLANK,
  said: `${fieldOf(BLANK.field).label}, mapped from ${fieldOf(BLANK.field).column}. ${outcomeSentence(BLANK.field, [])}`,
};

export function reduceDesk(state: DeskState, action: DeskAction): DeskState {
  const next = apply(state, action);
  if (next === state) return state;
  return { ...next, said: sayAfter(action, state, next) };
}

/** The usual path, for "Play it for me": each field's story once. */
export function playScript(): DeskAction[] {
  return [
    { type: "reset" },
    { type: "field", field: "company_name" },
    { type: "suggest", id: "P004" },
    { type: "field", field: "phone" },
    { type: "add", rule: { op: "regex_replace", pattern: EXTENSION_PATTERN, replacement: "" } },
    { type: "field", field: "addr_street" },
    { type: "ask" },
    { type: "adopt", index: 0 },
    { type: "add", rule: { op: "replace", from: "Avenue", to: "Ave" } },
  ];
}

/**
 * The longest sentences the status line can say, so it reserves their height
 * and the desk never changes size as the visitor works it. A sentence never
 * names a rule's parameters, so its length is bounded by the field, the
 * action and the counts; each field's worst case says every effect at once,
 * with two-digit counts.
 */
export function longestStatuses(count = 3): string[] {
  const said = new Set<string>([DESK_START.said]);
  const worst: Outcome = {
    shown: SAMPLE,
    changed: SAMPLE,
    standardizedChanged: SAMPLE,
    nowRead: SAMPLE,
    nowBlank: SAMPLE,
    spellingsBefore: SAMPLE,
    spellingsAfter: SAMPLE - 1,
  };
  for (const field of FIELDS) {
    said.add(
      `Added the suggested rules to ${field.label}. ${describeOutcome(field.key, MAX_RULES, worst)}`,
    );
  }
  let state = DESK_START;
  for (const action of playScript()) {
    state = reduceDesk(state, action);
    said.add(state.said);
  }
  for (const field of FIELDS) {
    const base: DeskState = { ...DESK_START, field: field.key };
    for (const op of BUILDER_OPS) {
      said.add(
        sayAfter({ type: "add", rule: { op: op.op } }, base, {
          ...base,
          rules: { ...NO_RULES, [field.key]: [{ op: "trim" }, { op: "trim" }] },
        }),
      );
    }
    for (const suggestion of suggestionsOf(field.key)) {
      said.add(reduceDesk(base, { type: "suggest", id: suggestion.id }).said);
    }
    said.add(reduceDesk(base, { type: "move", index: 0, delta: 1 }).said);
  }
  return [...said].sort((a, b) => b.length - a.length).slice(0, count);
}

/* ── The API call ────────────────────────────────────────────────────────── */

/** The operation, as `openapi.public.json` names it. */
export const PREVIEW_CALL = {
  method: "POST",
  operation: "/v1/orgs/{org}/datasets/{ds}/transforms/preview",
} as const;

export type ApiLine = { text: string; changed: boolean };

/**
 * The request body, a key a line. The draft is the dataset's whole config as
 * one string; the panel prints it after the body, as YAML.
 */
export function requestBody(state: DeskState): string[] {
  return [
    "{",
    `  "source": ${JSON.stringify(SOURCE.name)},`,
    `  "attribute": ${JSON.stringify(state.field)},`,
    `  "sample": ${String(SAMPLE)},`,
    `  "yaml": "<the draft below>"`,
    "}",
  ];
}

/** The order a rule's keys are written in: `op`, then the builder's parameters. */
function paramKeys(rule: TransformRule): string[] {
  if (rule.op === "dictionary") return ["map"];
  return BUILDER_OPS.find((spec) => spec.op === rule.op)?.params.map((param) => param.key) ?? [];
}

function scalar(value: unknown): string {
  return typeof value === "number" ? String(value) : JSON.stringify(String(value));
}

/** One field's rules as YAML lines, under its key. */
function fieldYaml(field: FieldKey, rules: readonly TransformRule[]): string[] {
  const lines = [`  ${field}:`];
  for (const rule of rules) {
    lines.push(`    - op: ${String(rule.op)}`);
    for (const key of paramKeys(rule)) {
      if (key === "map") {
        lines.push("      map:");
        for (const [from, to] of Object.entries((rule.map ?? {}) as Record<string, string>)) {
          lines.push(`        ${JSON.stringify(from)}: ${JSON.stringify(to)}`);
        }
      } else if (rule[key] !== undefined) {
        lines.push(`      ${key}: ${scalar(rule[key])}`);
      }
    }
  }
  return lines;
}

/**
 * The draft's whole `transforms` block, as YAML the config takes: every field
 * with rules, in the product's order. Strings are double-quoted, which YAML
 * reads exactly as JSON does, so the block parses back to the rules.
 */
export function draftYaml(rules: RuleSet): string[] {
  const fields = FIELDS.filter((field) => rules[field.key].length > 0);
  if (fields.length === 0) return [];
  return ["transforms:", ...fields.flatMap((field) => fieldYaml(field.key, rules[field.key]))];
}

/**
 * The draft as the API panel prints it: the field on screen in full and
 * marked, any other field's rules folded to a comment, so the window holds
 * one field's four rules at most.
 */
export function transformsYaml(state: DeskState): ApiLine[] {
  const fields = FIELDS.filter((field) => state.rules[field.key].length > 0);
  if (fields.length === 0)
    return [{ text: "# no transforms: every value as delivered", changed: false }];
  const lines: ApiLine[] = [{ text: "transforms:", changed: false }];
  for (const field of fields) {
    const rules = state.rules[field.key];
    if (field.key === state.field) {
      for (const text of fieldYaml(field.key, rules)) lines.push({ text, changed: true });
    } else {
      lines.push({ text: `  # ${field.key}: ${plural(rules.length, "rule")}`, changed: false });
    }
  }
  return lines;
}

/** A rule in the builder's words. Re-exported so the desk has one import. */
export { describeRule };
