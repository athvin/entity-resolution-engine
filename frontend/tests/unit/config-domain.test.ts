import { describe, expect, it } from "vitest";

import {
  addSourceBlock,
  applyEdits,
  type BlockingRule,
  blockingWarnings,
  changedRanks,
  diffLines,
  isComparisonLevel,
  moveSourceTrust,
  parseConfig,
  tierForEdits,
  trustOrder,
} from "@/lib/domain/config";

const CONFIG = `tenant: acme
# a load-bearing comment that must survive edits
thresholds:
  auto_merge: 0.95
  review_low: 0.60
blocking:
  - { key_type: email_exact, expr: "email" }
comparisons:
  email: { levels: [exact, username_exact, null], tf: true }
survivorship:
  email: [validated, source_priority, recency]
  given_name: [source_priority, frequency]
sources:
  crm:
    priority_rank: 1
`;

describe("config parsing", () => {
  it("extracts the structured studio view", () => {
    const view = parseConfig(CONFIG);
    expect(view.tenant).toBe("acme");
    expect(view.thresholds).toEqual({ auto_merge: 0.95, review_low: 0.6 });
    expect(view.survivorship.email).toEqual(["validated", "source_priority", "recency"]);
    expect(view.blocking[0]).toEqual({ key_type: "email_exact", expr: "email" });
    expect(view.comparisons.email).toEqual({
      levels: ["exact", "username_exact", "null"],
      tf: true,
    });
    expect(view.sources).toEqual(["crm"]);
  });
});

describe("applying studio edits", () => {
  it("rewrites thresholds while preserving comments and untouched blocks", () => {
    const next = applyEdits(CONFIG, {
      thresholds: { auto_merge: 0.97, review_low: 0.65 },
    });
    expect(next).toContain("auto_merge: 0.97");
    expect(next).toContain("review_low: 0.65");
    expect(next).toContain("# a load-bearing comment that must survive edits");
    expect(next).toContain("key_type: email_exact");
    expect(parseConfig(next).survivorship.email).toEqual([
      "validated",
      "source_priority",
      "recency",
    ]);
  });

  it("reorders a survivorship chain in flow style", () => {
    const next = applyEdits(CONFIG, {
      survivorship: { email: ["recency", "validated"] },
    });
    expect(parseConfig(next).survivorship.email).toEqual(["recency", "validated"]);
    expect(next).toMatch(/email:\s*\[\s*recency,\s*validated\s*\]/);
    // The other chain is untouched.
    expect(parseConfig(next).survivorship.given_name).toEqual(["source_priority", "frequency"]);
  });

  it("adds a wizard source block and refuses duplicates", () => {
    const next = addSourceBlock(CONFIG, "erp", { adapter: "csv", priority_rank: 2 });
    expect(parseConfig(next).sources).toEqual(["crm", "erp"]);
    expect(() => addSourceBlock(next, "erp", {})).toThrow(/already exists/);
  });

  it("labels threshold/survivorship edits tier A", () => {
    expect(tierForEdits({ thresholds: { auto_merge: 0.9, review_low: 0.6 } })).toBe("A");
    expect(tierForEdits({})).toBeNull();
  });

  it("mirrors the server's tier table: blocking B, comparisons C, C wins", () => {
    expect(tierForEdits({ blocking: [{ key_type: "k", expr: "email" }] })).toBe("B");
    expect(tierForEdits({ comparisons: { email: { levels: ["exact"], tf: false } } })).toBe("C");
    expect(
      tierForEdits({
        blocking: [{ key_type: "k", expr: "email" }],
        comparisons: { email: { levels: ["exact"], tf: false } },
      }),
    ).toBe("C");
  });

  it("rewrites blocking rules while preserving every untouched block", () => {
    const next = applyEdits(CONFIG, {
      blocking: [
        { key_type: "email_exact", expr: "email" },
        { key_type: "name_dob", expr: "family_name || '|' || birth_date" },
      ],
    });
    expect(parseConfig(next).blocking).toEqual([
      { key_type: "email_exact", expr: "email" },
      { key_type: "name_dob", expr: "family_name || '|' || birth_date" },
    ]);
    expect(next).toContain("# a load-bearing comment that must survive edits");
    // The serializer may re-space a flow list; the untouched levels survive.
    expect(next).toMatch(/levels: \[ ?exact, username_exact, null ?\]/);
    expect(parseConfig(next).thresholds).toEqual({ auto_merge: 0.95, review_low: 0.6 });
  });

  it("rewrites one comparison in flow style, null token round-tripping", () => {
    const next = applyEdits(CONFIG, {
      comparisons: { email: { levels: ["exact", "jaro_winkler:0.92", "null"], tf: false } },
    });
    const view = parseConfig(next);
    expect(view.comparisons.email).toEqual({
      levels: ["exact", "jaro_winkler:0.92", "null"],
      tf: false,
    });
    // The rewritten levels stay a one-line flow list, and yaml null is a real null.
    expect(next).toMatch(/levels: \[.*exact.*jaro_winkler:0\.92.*null.*\]/);
    expect(next).toContain("# a load-bearing comment that must survive edits");
  });

  it("warns on the obvious blocking mistakes without pretending to validate", () => {
    expect(blockingWarnings({ key_type: "k", expr: "email" })).toEqual([]);
    expect(blockingWarnings({ key_type: "", expr: "" })).toEqual([
      "key_type is empty",
      "expr is empty",
    ]);
    expect(blockingWarnings({ key_type: "k", expr: "substr(email, 1" })).toContain(
      "parentheses are unbalanced",
    );
    expect(blockingWarnings({ key_type: "k", expr: "mystery_column" })).toContain(
      "expr references no known standardized column",
    );
  });

  it("accepts every engine level token and refuses strangers", () => {
    for (const token of ["exact", "username_exact", "variant_match", "dob_same_year_month"]) {
      expect(isComparisonLevel(token)).toBe(true);
    }
    expect(isComparisonLevel("null")).toBe(true);
    expect(isComparisonLevel("jaro_winkler:0.9")).toBe(true);
    expect(isComparisonLevel("jaro_winkler:1.5")).toBe(false);
    expect(isComparisonLevel("phonetic")).toBe(false);
  });
});

describe("line diff", () => {
  it("marks added and removed lines around a stable context", () => {
    const diff = diffLines("a\nb\nc", "a\nB\nc");
    expect(diff).toEqual([
      { kind: "same", text: "a" },
      { kind: "removed", text: "b" },
      { kind: "added", text: "B" },
      { kind: "same", text: "c" },
    ]);
  });
});

describe("related-record features (E11a)", () => {
  const WITH_FEATURE = `tenant: acme
thresholds:
  auto_merge: 0.95
  review_low: 0.60
features:
  related:
    - prefix: employer
      key_column: employer_id
      target_source: crm
      attributes: [given_name, addr_city]
blocking:
  - { key_type: employer_exact, expr: "employer_given_name" }
comparisons:
  employer_given_name: { levels: [exact, null] }
sources:
  crm: {}
`;

  it("derives the borrowed column names the way the server does", () => {
    // `prefix_attribute`, matching `RelatedFeature::column_for`. Derived rather
    // than read from a separate list so the two cannot disagree about what a
    // borrowed column is called.
    const view = parseConfig(WITH_FEATURE);
    expect(view.derivedColumns).toEqual(["employer_given_name", "employer_addr_city"]);
  });

  it("a config with no features block derives nothing", () => {
    expect(parseConfig(CONFIG).derivedColumns).toEqual([]);
  });

  it("a blocking expr on a borrowed column does not warn", () => {
    // THE point. A borrowed column is a real column by the time the engine
    // scores — the publish gate adds it to its valid set for the same reason —
    // so declaring a feature and then being warned for using it would make the
    // block decorative.
    const view = parseConfig(WITH_FEATURE);
    const rule = view.blocking[0];
    expect(rule).toBeDefined();
    expect(blockingWarnings(rule as BlockingRule, view.derivedColumns)).toEqual([]);
  });

  it("still warns when the expr references nothing known", () => {
    // The guard has to keep working, or it would pass everything once any
    // feature is declared.
    const view = parseConfig(WITH_FEATURE);
    const warnings = blockingWarnings(
      { key_type: "bogus", expr: "not_a_column" },
      view.derivedColumns,
    );
    expect(warnings).toContain("expr references no known standardized column");
  });

  it("without the derived columns the same expr WOULD warn", () => {
    // Pins why the parameter exists: the default-empty call is the old
    // behaviour, so this is the before/after in one assertion.
    const view = parseConfig(WITH_FEATURE);
    const rule = view.blocking[0];
    expect(rule).toBeDefined();
    expect(blockingWarnings(rule as BlockingRule)).toContain(
      "expr references no known standardized column",
    );
  });
});

describe("versioned replacement dictionaries", () => {
  it("round-trips named mappings and prior transforms while preserving other blocks", () => {
    const initial = `${CONFIG}\ntransforms:\n  address_line:\n    - op: trim\n    - op: regex_replace\n      pattern: " +"\n      replacement: " "\n`;
    const view = parseConfig(initial);
    const transforms = {
      ...view.transforms,
      address_line: [
        ...(view.transforms.address_line ?? []),
        { op: "named_dictionary", dictionary: "streets", mode: "words" },
      ],
    };
    const next = applyEdits(initial, {
      replacementDictionaries: { streets: { Strasse: "Street", "O'Way": "O'Road" } },
      transforms,
    });
    expect(parseConfig(next).replacementDictionaries.streets).toEqual({
      Strasse: "Street",
      "O'Way": "O'Road",
    });
    expect(parseConfig(next).transforms).toEqual(transforms);
    expect(parseConfig(next).blocking).toEqual(view.blocking);
    expect(next).toContain("# a load-bearing comment that must survive edits");
    const removed = applyEdits(next, { replacementDictionaries: {}, transforms: {} });
    expect(removed).not.toContain("replacement_dictionaries:");
    expect(parseConfig(removed).transforms).toEqual({});
    expect(tierForEdits({ replacementDictionaries: {} })).toBe("C");
    expect(tierForEdits({ transforms: {} })).toBe("C");
  });

  it("handles malformed optional blocks and preserves prototype-like literal names", () => {
    for (const value of ["null", "[]", "oops"]) {
      const view = parseConfig(
        `${CONFIG}\nreplacement_dictionaries: ${value}\ntransforms: ${value}\n`,
      );
      expect(view.replacementDictionaries).toEqual({});
      expect(view.transforms).toEqual({});
    }
    const view = parseConfig(
      `${CONFIG}\nreplacement_dictionaries:\n  bad: []\n  missing: null\n  words: {yes: 5, ok: fine}\n  __proto__: {constructor: safe}\ntransforms:\n  bad: false\n  email: [null, [], false, {op: trim}]\n`,
    );
    expect(view.replacementDictionaries.words).toEqual({ ok: "fine" });
    expect(Object.hasOwn(view.replacementDictionaries, "__proto__")).toBe(true);
    expect(
      parseConfig(applyEdits(CONFIG, { replacementDictionaries: view.replacementDictionaries }))
        .replacementDictionaries,
    ).toEqual(view.replacementDictionaries);
    expect(view.transforms).toEqual({ email: [{ op: "trim" }] });
  });
});

// #1616: source trust is the order `source_priority` survivorship reads.
describe("source trust", () => {
  const TRUSTED = `${CONFIG}  billing:
    priority_rank: 20
  webforms:
    priority_rank: 30
`;

  it("reads each source's rank, most trusted first", () => {
    const view = parseConfig(TRUSTED);
    expect(view.sourceRanks).toEqual({ crm: 1, billing: 20, webforms: 30 });
    expect(trustOrder(view.sourceRanks)).toEqual(["crm", "billing", "webforms"]);
  });

  it("moves a source by reassigning the ranks the document already uses", () => {
    const ranks = { crm: 1, billing: 20, webforms: 30 };
    const moved = moveSourceTrust(ranks, "crm", 1);
    expect(trustOrder(moved)).toEqual(["billing", "crm", "webforms"]);
    expect(moved).toEqual({ billing: 1, crm: 20, webforms: 30 });
    // Only the two that swapped are an edit.
    expect(changedRanks(ranks, moved)).toEqual({ billing: 1, crm: 20 });
    // The ends do not wrap.
    expect(moveSourceTrust(ranks, "crm", -1)).toBe(ranks);
    expect(moveSourceTrust(ranks, "webforms", 1)).toBe(ranks);
    expect(moveSourceTrust(ranks, "missing", 1)).toBe(ranks);
  });

  it("writes only the moved ranks, and only onto sources the document declares", () => {
    const out = applyEdits(TRUSTED, { sourcePriority: { billing: 1, crm: 20, ghost: 5 } });
    const view = parseConfig(out);
    expect(view.sourceRanks).toEqual({ crm: 20, billing: 1, webforms: 30 });
    expect(view.sources).toEqual(["crm", "billing", "webforms"]);
    expect(out).toContain("# a load-bearing comment that must survive edits");
  });

  it("costs a re-assembly, not a retrain", () => {
    expect(tierForEdits({ sourcePriority: { crm: 2 } })).toBe("A");
  });
});
