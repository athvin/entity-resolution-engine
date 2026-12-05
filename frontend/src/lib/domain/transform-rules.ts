/**
 * Cleanup rules (`transforms`) as the transform builder edits them (#1615).
 *
 * A rule is one single-column operation applied to the RAW value before
 * standardization, in order; the engine's authority is
 * `er_config::TransformRule`. The builder offers the operations that take
 * plain parameters. `dictionary`, `named_dictionary` and `ignore_words` read a
 * mapping or a named list, and are edited where those lists live — the builder
 * still shows and removes them, so a chain is never half-visible.
 */

import type { ProfileFindingRow } from "@/lib/query/profile";

export type TransformRule = Record<string, unknown>;

export interface RuleParam {
  key: string;
  label: string;
  kind: "text" | "number";
}

export interface RuleOp {
  op: string;
  label: string;
  params: RuleParam[];
}

/** The operations the builder can add, in the order it offers them. */
export const BUILDER_OPS: RuleOp[] = [
  { op: "trim", label: "Trim surrounding spaces", params: [] },
  { op: "lower", label: "Lower-case", params: [] },
  { op: "upper", label: "Upper-case", params: [] },
  {
    op: "strip",
    label: "Remove characters",
    params: [{ key: "chars", label: "Characters", kind: "text" }],
  },
  {
    op: "replace",
    label: "Replace text",
    params: [
      { key: "from", label: "Find", kind: "text" },
      { key: "to", label: "Replace with", kind: "text" },
    ],
  },
  {
    op: "regex_replace",
    label: "Replace a pattern",
    params: [
      { key: "pattern", label: "Pattern", kind: "text" },
      { key: "replacement", label: "Replace with", kind: "text" },
    ],
  },
  {
    op: "substring",
    label: "Keep part of the value",
    params: [
      { key: "start", label: "From character", kind: "number" },
      { key: "length", label: "Length", kind: "number" },
    ],
  },
  {
    op: "default",
    label: "Fill a blank value",
    params: [{ key: "value", label: "Value", kind: "text" }],
  },
];

function quoted(value: unknown): string {
  return `“${typeof value === "string" ? value : JSON.stringify(value)}”`;
}

/** A rule in a few words, for a chip or a column heading. */
export function describeRule(rule: TransformRule): string {
  switch (rule.op) {
    case "trim":
      return "trim";
    case "lower":
      return "lower-case";
    case "upper":
      return "upper-case";
    case "strip":
      return `remove ${quoted(rule.chars)}`;
    case "replace":
      return `${quoted(rule.from)} → ${quoted(rule.to)}`;
    case "regex_replace":
      return `/${String(rule.pattern)}/ → ${quoted(rule.replacement ?? "")}`;
    case "substring":
      return `characters ${String(rule.start)}–${String(Number(rule.start) + Number(rule.length) - 1)}`;
    case "default":
      return `blank → ${quoted(rule.value)}`;
    case "dictionary":
      return `dictionary (${String(Object.keys((rule.map as object | undefined) ?? {}).length)})`;
    case "named_dictionary":
      return `dictionary ${quoted(rule.dictionary)}`;
    case "ignore_words":
      return `drop words in ${quoted(rule.dictionary)}`;
    default:
      return String(rule.op);
  }
}

/**
 * A rule from the add form's inputs, or an error to show beside them. Numbers
 * are parsed here because the engine's `substring` takes integers and a string
 * "3" would fail the draft's parse rather than the form.
 */
export function ruleFromForm(
  op: string,
  values: Record<string, string>,
): { rule: TransformRule } | { error: string } {
  const spec = BUILDER_OPS.find((candidate) => candidate.op === op);
  if (spec === undefined) return { error: `unknown operation ${op}` };
  const rule: TransformRule = { op };
  for (const param of spec.params) {
    const raw = values[param.key] ?? "";
    if (param.kind === "number") {
      const parsed = Number.parseInt(raw, 10);
      if (!Number.isInteger(parsed) || parsed < (param.key === "start" ? 1 : 0)) {
        return { error: `${param.label} must be a whole number` };
      }
      rule[param.key] = parsed;
    } else {
      // Empty is a legitimate `to` or `replacement` (delete the match); the
      // thing being searched for, or removed, cannot be.
      if (raw === "" && ["chars", "from", "pattern", "value"].includes(param.key)) {
        return { error: `${param.label} is required` };
      }
      rule[param.key] = raw;
    }
  }
  return { rule };
}

/** A pre-filled rule offered for a finding or a known shape. */
export interface RuleSuggestion {
  /** Stable key for the button. */
  id: string;
  /** What it does, in the button's words. */
  label: string;
  /** Why it is offered — the finding's own sentence, when there is one. */
  reason: string;
  rules: TransformRule[];
}

/**
 * Rules suggested for one column, from its profile's findings and from the
 * attribute it is mapped to (#1615).
 *
 * - P005 (values collapse under case and spacing): normalise both, the same
 *   normalisation the profile measured with.
 * - P004 (placeholder values): map each placeholder to blank, so it stops
 *   comparing equal to every other placeholder.
 * - a phone column: remove the punctuation its formats differ by.
 */
export function suggestedRules(
  findings: readonly ProfileFindingRow[],
  column: string,
  attribute: string,
): RuleSuggestion[] {
  const out: RuleSuggestion[] = [];
  for (const finding of findings) {
    if (finding.column_name !== column) continue;
    if (finding.code === "P005") {
      out.push({
        id: "P005",
        label: "Normalise case and spacing",
        reason: finding.message,
        rules: [
          { op: "trim" },
          { op: "lower" },
          { op: "regex_replace", pattern: "\\s+", replacement: " " },
        ],
      });
    }
    if (finding.code === "P004") {
      const detail = finding.detail as { placeholders?: { value?: unknown }[] } | null;
      const placeholders = (detail?.placeholders ?? [])
        .map((entry) => entry.value)
        .filter((value): value is string => typeof value === "string" && value !== "");
      if (placeholders.length > 0) {
        out.push({
          id: "P004",
          label: "Blank the placeholder values",
          reason: finding.message,
          rules: [
            { op: "dictionary", map: Object.fromEntries(placeholders.map((value) => [value, ""])) },
          ],
        });
      }
    }
  }
  if (attribute === "phone") {
    out.push({
      id: "phone-punctuation",
      label: "Remove phone punctuation",
      reason: "Phone numbers arrive as (415) 555-0100, 415-555-0100 and 415.555.0100 alike.",
      rules: [{ op: "strip", chars: "()-. " }],
    });
  }
  return out;
}

/**
 * A source analysis' cleanup proposals (#1614) for one attribute, as builder
 * suggestions (#1698). Each proposal is already the config's own rule shape
 * (`{"op": "trim"}`, `{"op": "strip", "chars": "()-"}`), so it goes into the
 * draft exactly as the builder's own form would write it — and, like every
 * suggestion, only when a person presses it.
 */
export function analysisSuggestions(
  cleanup: readonly { attribute: string; rule: TransformRule; reason: string }[],
  attribute: string,
): RuleSuggestion[] {
  return cleanup
    .filter((item) => item.attribute === attribute)
    .map((item, index) => ({
      id: `analysis-${String(index)}`,
      label: `Suggested: ${describeRule(item.rule)}`,
      reason: item.reason,
      rules: [item.rule],
    }));
}
