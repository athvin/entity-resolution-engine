import { describe, expect, it } from "vitest";

import {
  BUILDER_OPS,
  analysisSuggestions,
  describeRule,
  ruleFromForm,
  suggestedRules,
} from "@/lib/domain/transform-rules";
import type { ProfileFindingRow } from "@/lib/query/profile";

describe("transform rules", () => {
  it("builds each builder operation from its form, with typed parameters", () => {
    expect(ruleFromForm("trim", {})).toEqual({ rule: { op: "trim" } });
    expect(ruleFromForm("strip", { chars: "()-" })).toEqual({
      rule: { op: "strip", chars: "()-" },
    });
    expect(ruleFromForm("replace", { from: "St.", to: "" })).toEqual({
      rule: { op: "replace", from: "St.", to: "" },
    });
    expect(ruleFromForm("substring", { start: "2", length: "3" })).toEqual({
      rule: { op: "substring", start: 2, length: 3 },
    });
    for (const op of BUILDER_OPS) {
      expect(
        describeRule({
          op: op.op,
          chars: "x",
          from: "a",
          to: "b",
          pattern: "p",
          start: 1,
          length: 2,
          value: "v",
        }),
      ).not.toBe("");
    }
  });

  it("refuses what the engine would refuse, in the form's words", () => {
    expect(ruleFromForm("strip", { chars: "" })).toEqual({ error: "Characters is required" });
    expect(ruleFromForm("substring", { start: "0", length: "3" })).toEqual({
      error: "From character must be a whole number",
    });
    expect(ruleFromForm("nope", {})).toEqual({ error: "unknown operation nope" });
  });

  it("describes a chain the way a column heading needs it", () => {
    expect(describeRule({ op: "replace", from: "Street", to: "St" })).toBe("“Street” → “St”");
    expect(describeRule({ op: "substring", start: 2, length: 3 })).toBe("characters 2–4");
    expect(describeRule({ op: "dictionary", map: { a: "b", c: "d" } })).toBe("dictionary (2)");
    expect(describeRule({ op: "ignore_words", dictionary: "legal_suffixes" })).toBe(
      "drop words in “legal_suffixes”",
    );
  });

  it("turns a column's findings into pre-filled rules", () => {
    const findings: ProfileFindingRow[] = [
      {
        code: "P005",
        severity: "warning",
        column_name: "City",
        message: "`City`: 216 distinct raw, 180 distinct normalized.",
        detail: null,
      },
      {
        code: "P004",
        severity: "error",
        column_name: "City",
        message: "`City` holds placeholder values.",
        detail: { placeholders: [{ value: "N/A" }, { value: "unknown" }, { value: null }] },
      },
      {
        code: "P005",
        severity: "warning",
        column_name: "Other",
        message: "another column",
        detail: null,
      },
    ];
    const suggested = suggestedRules(findings, "City", "addr_city");
    expect(suggested.map((s) => s.id)).toEqual(["P005", "P004"]);
    expect(suggested[0]?.rules).toEqual([
      { op: "trim" },
      { op: "lower" },
      { op: "regex_replace", pattern: "\\s+", replacement: " " },
    ]);
    expect(suggested[1]?.rules).toEqual([{ op: "dictionary", map: { "N/A": "", unknown: "" } }]);
    expect(suggested[1]?.reason).toContain("placeholder");
  });

  it("offers phone punctuation for a phone column, finding or not", () => {
    const suggested = suggestedRules([], "Phone", "phone");
    expect(suggested).toHaveLength(1);
    expect(suggested[0]?.rules).toEqual([{ op: "strip", chars: "()-. " }]);
  });
});

describe("a source analysis' cleanup in the builder (#1698)", () => {
  const cleanup = [
    { attribute: "phone", rule: { op: "strip", chars: "()- " }, reason: "Punctuation varies." },
    { attribute: "domain", rule: { op: "lower" }, reason: "Letter case varies." },
    { attribute: "phone", rule: { op: "trim" }, reason: "Values are padded." },
  ];

  it("offers the proposals for the field on screen, each as the rule it is", () => {
    const offered = analysisSuggestions(cleanup, "phone");
    expect(offered.map((s) => s.rules)).toEqual([
      [{ op: "strip", chars: "()- " }],
      [{ op: "trim" }],
    ]);
    expect(offered[0]?.label).toBe(`Suggested: ${describeRule({ op: "strip", chars: "()- " })}`);
    expect(offered[0]?.reason).toBe("Punctuation varies.");
    expect(new Set(offered.map((s) => s.id)).size).toBe(2);
  });

  it("offers nothing for a field the analysis proposed nothing for", () => {
    expect(analysisSuggestions(cleanup, "email")).toEqual([]);
    expect(analysisSuggestions([], "phone")).toEqual([]);
  });
});
