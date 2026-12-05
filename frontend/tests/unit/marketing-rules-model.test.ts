import { describe, expect, it } from "vitest";

import publicDoc from "@/lib/api/openapi.public.json";
import { MERIDIAN_GOLDEN, MERIDIAN_SOURCES } from "@/components/marketing/scene/meridian";
import {
  CONFIG_CALLS,
  DEFAULT_RULES,
  DEFAULT_TRUST,
  FIELDS,
  RULES,
  chainOf,
  configLines,
  decide,
  decideAll,
  describeChange,
  diffRules,
  explain,
  moveSource,
  placeSource,
  provenance,
  type RuleKey,
} from "@/components/marketing/scene/rules-model";
import { ACCOUNT_GOLDEN_ATTRIBUTES } from "@/lib/domain/attributes";

/** The tokens `er-golden/src/survivorship.rs` `rule_terms` accepts. */
const PRODUCT_RULE_TOKENS = [
  "source_priority",
  "recency",
  "frequency",
  "most_common",
  "completeness",
  "validated",
  "longest",
  "shortest",
  "numeric_max",
  "numeric_min",
];

/** An account's survivable scalars (`er-golden` `ACCT_SCALAR_ATTRIBUTES`) and its address group. */
const ACCOUNT_SURVIVORSHIP_KEYS = ["company_name", "domain", "phone_e164", "address"];

const doc = publicDoc as unknown as { paths: Record<string, Record<string, unknown> | undefined> };

describe("the rule desk's model", () => {
  it("speaks the product's rule tokens and an account's survivorship keys", () => {
    for (const rule of RULES) expect(PRODUCT_RULE_TOKENS).toContain(rule.key);
    expect(FIELDS.map((field) => field.key)).toEqual(ACCOUNT_SURVIVORSHIP_KEYS);
    // Every scalar is a golden attribute an account record actually has.
    const golden = ACCOUNT_GOLDEN_ATTRIBUTES.map((attribute) => attribute.key as string);
    for (const key of ["company_name", "domain", "phone_e164"]) expect(golden).toContain(key);
  });

  it("opens on the record the rest of the site shows", () => {
    const decisions = decideAll(DEFAULT_RULES, DEFAULT_TRUST);
    const shown = Object.fromEntries(decisions.map((d) => [d.field, d.winner.shown]));
    const golden = Object.fromEntries(MERIDIAN_GOLDEN.map((value) => [value.field, value.value]));
    expect(shown.company_name).toBe(golden.Name);
    expect(shown.phone_e164).toBe(golden.Phone);
    expect(shown.address).toBe(golden.Address);
  });

  // Each rule ranks the way its ORDER BY term does; the outcomes are
  // computed from meridian.ts, never written per state.
  it("ranks each rule as the product does", () => {
    // recency: the API record changed last.
    expect(decide("phone_e164", "recency", DEFAULT_TRUST).winner.source).toBe("api");
    // most_common: two of three hold +1 415 555 0142; trust breaks the tie between them.
    const common = decide("phone_e164", "most_common", DEFAULT_TRUST);
    expect(common.winner.value).toBe("+1 415 555 0142");
    expect(common.held).toEqual(["salesforce", "csv"]);
    expect(common.decidedBy).toBe("most_common");
    expect(decide("phone_e164", "most_common", ["csv", "api", "salesforce"]).winner.source).toBe(
      "csv",
    );
    // completeness: the CSV row's address has the suite.
    const complete = decide("address", "completeness", DEFAULT_TRUST);
    expect(complete.winner.source).toBe("csv");
    expect(complete.winner.shown).toBe(MERIDIAN_SOURCES[1].raw.address);
    // source_priority: whoever is first.
    expect(
      decide("company_name", "source_priority", ["api", "csv", "salesforce"]).winner.source,
    ).toBe("api");
  });

  it("falls back to trust on a tie, and says so", () => {
    const tie = decide("company_name", "most_common", ["csv", "salesforce", "api"]);
    expect(tie.winner.count).toBe(3);
    expect(tie.held).toEqual(["csv"]);
    expect(tie.decidedBy).toBe("source_priority");
    expect(tie.winner.source).toBe("csv");
    expect(explain(tie)).toBe(
      "All three hold the same name once cleaned, so the tie goes to the source you trust most: CSV upload.",
    );
    expect(provenance(tie)).toBe("from CSV upload · the most common value, tie to trust");
  });

  it("explains each choice in the visitor's terms", () => {
    expect(explain(decide("domain", "recency", DEFAULT_TRUST))).toBe(
      "API changed most recently, on 2 November, so its domain wins.",
    );
    expect(explain(decide("company_name", "source_priority", DEFAULT_TRUST))).toBe(
      "You put Salesforce first, so its name wins.",
    );
    expect(explain(decide("phone_e164", "most_common", DEFAULT_TRUST))).toBe(
      "Two of the three hold this phone once cleaned, so it wins.",
    );
    expect(explain(decide("address", "completeness", DEFAULT_TRUST))).toContain(
      "its parts come together from that one record",
    );
  });

  it("writes the chain the product runs, with trust breaking ties", () => {
    expect(chainOf("source_priority")).toEqual(["source_priority"]);
    for (const rule of ["recency", "most_common", "completeness"] as RuleKey[])
      expect(chainOf(rule)).toEqual([rule, "source_priority"]);
  });

  it("produces a config the API takes, and marks what the visitor changed", () => {
    for (const call of Object.values(CONFIG_CALLS))
      expect(doc.paths[call.operation]?.[call.method.toLowerCase()]).toBeDefined();

    const lines = configLines(DEFAULT_RULES, DEFAULT_TRUST).map((line) => line.text);
    expect(lines).toContain("  company_name: [source_priority]");
    expect(lines).toContain("  phone_e164: [most_common, source_priority]");
    expect(lines).toContain("    priority_rank: 1");
    expect(configLines(DEFAULT_RULES, DEFAULT_TRUST).some((line) => line.changed)).toBe(false);

    const changed = configLines({ ...DEFAULT_RULES, domain: "most_common" }, [
      "api",
      "salesforce",
      "csv",
    ]).filter((line) => line.changed);
    expect(changed.map((line) => line.text)).toEqual([
      "  api:",
      "  salesforce:",
      "  csv_upload:",
      "  domain: [most_common, source_priority]",
    ]);
  });

  it("reorders the trust list by a move or a drop", () => {
    expect(moveSource(DEFAULT_TRUST, "api", -1)).toEqual(["salesforce", "api", "csv"]);
    expect(moveSource(DEFAULT_TRUST, "salesforce", -1)).toBe(DEFAULT_TRUST);
    expect(placeSource(DEFAULT_TRUST, "api", 0)).toEqual(["api", "salesforce", "csv"]);
    expect(placeSource(DEFAULT_TRUST, "salesforce", 2)).toEqual(["csv", "api", "salesforce"]);
  });

  it("says what a change did to the record", () => {
    const before = decideAll(DEFAULT_RULES, DEFAULT_TRUST);
    const after = decideAll(DEFAULT_RULES, ["api", "salesforce", "csv"]);
    expect(describeChange("Trust order: API, Salesforce, CSV upload.", before, after)).toBe(
      "Trust order: API, Salesforce, CSV upload. Name is now Meridian Supply Co, from API.",
    );
    expect(describeChange("Nothing.", before, before)).toBe(
      "Nothing. The golden record is unchanged.",
    );
  });

  // #1617 has not shipped: a suggestion's shape exists, and no copy claims one.
  it("can describe a suggestion as a diff, field by field", () => {
    expect(diffRules(DEFAULT_RULES, { ...DEFAULT_RULES, domain: "most_common" })).toEqual([
      { field: "domain", from: "recency", to: "most_common" },
    ]);
  });
});
