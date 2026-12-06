import { readFileSync } from "node:fs";
import { join } from "node:path";

import { describe, expect, it } from "vitest";

import publicDoc from "@/lib/api/openapi.public.json";
import { MERIDIAN_GOLDEN, MERIDIAN_SOURCES } from "@/components/marketing/scene/meridian";
import {
  AGREEMENT_GAP,
  CONFIG_CALLS,
  DATASET_CONTESTS,
  DATASET_STATS,
  DEFAULT_RULES,
  DEFAULT_TRUST,
  FIELDS,
  MIN_CONTESTED,
  RECENCY_AGREES,
  RULES,
  SOURCE_TOKEN,
  SUGGEST_CALL,
  VALID_GAP,
  chainOf,
  chainWords,
  configLines,
  decide,
  decideAll,
  describeChange,
  diffRules,
  explain,
  moveSource,
  placeSource,
  provenance,
  suggest,
  type RuleKey,
  type Rules,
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
    expect(shown.domain).toBe(golden.Domain);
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
      "  domain: [most_common, source_priority]",
    ]);
  });

  it("reorders the trust list by a move or a drop", () => {
    expect(moveSource(DEFAULT_TRUST, "csv", -1)).toEqual(["salesforce", "csv", "api"]);
    expect(moveSource(DEFAULT_TRUST, "salesforce", -1)).toBe(DEFAULT_TRUST);
    expect(placeSource(DEFAULT_TRUST, "api", 0)).toEqual(["api", "salesforce", "csv"]);
    expect(placeSource(DEFAULT_TRUST, "salesforce", 2)).toEqual(["api", "csv", "salesforce"]);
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

  it("describes a suggestion as a diff, field by field, chains whole", () => {
    expect(diffRules(DEFAULT_RULES, { ...DEFAULT_RULES, domain: "most_common" })).toEqual([
      {
        field: "domain",
        from: ["recency", "source_priority"],
        to: ["most_common", "source_priority"],
      },
    ]);
    const accepted: Rules = { ...DEFAULT_RULES, domain: ["source_priority", "recency"] };
    expect(diffRules(DEFAULT_RULES, accepted)).toEqual([
      { field: "domain", from: ["recency", "source_priority"], to: ["source_priority", "recency"] },
    ]);
    expect(chainWords(["source_priority", "recency"])).toBe("Trusted source, then Most recent");
  });
});

const ER_AI = readFileSync(
  join(__dirname, "..", "..", "..", "rust", "crates", "er-ai", "src", "survivorship.rs"),
  "utf8",
);

/** A Rust string literal's text with its `\`-newline continuations folded. */
function folded(source: string): string {
  return source.replaceAll(/\\\n\s*/g, "");
}

describe("the suggestion (#1617)", () => {
  const answer = suggest(DEFAULT_RULES, DEFAULT_TRUST);

  // The newest record is the API's, and the API usually disagrees: recency is
  // the wrong rule for the domain, and the API belongs last.
  it("suggests a chain for the domain and a trust order over the page's rules", () => {
    expect(answer.rules).toEqual([
      {
        field: "domain",
        current: ["recency", "source_priority"],
        suggested: ["source_priority", "recency"],
        reason:
          "salesforce's domain agrees with another source 93% of the time and api's 41%, and the most recent record carries it only 34%: trust the source, not the date.",
      },
    ]);
    expect(answer.trust).toEqual({
      order: [
        { source: "salesforce", rank: 1, now: 1 },
        { source: "csv", rank: 2, now: 3 },
        { source: "api", rank: 3, now: 2 },
      ],
      reason:
        "Ordered by how often each source's values agree with another source where source trust decides (domain: salesforce 93% against api 41%).",
    });
  });

  it("recomposes the golden record from Meridian's own values, part by part", () => {
    const before = decideAll(DEFAULT_RULES, DEFAULT_TRUST);
    const withRule: Rules = { ...DEFAULT_RULES, domain: answer.rules[0]?.suggested ?? [] };
    const domain = decide("domain", withRule.domain, DEFAULT_TRUST);
    expect(domain.winner.source).toBe("salesforce");
    expect(domain.winner.shown).toBe(MERIDIAN_SOURCES[0].clean.domain);
    expect(domain.decidedBy).toBe("source_priority");
    expect(describeChange("Accepted.", before, decideAll(withRule, DEFAULT_TRUST))).toBe(
      `Accepted. Domain is now ${MERIDIAN_SOURCES[0].clean.domain}, from Salesforce.`,
    );
    const order = answer.trust?.order.map((place) => place.source) ?? [];
    expect(describeChange("Accepted.", before, decideAll(DEFAULT_RULES, order))).toBe(
      "Accepted. The golden record is unchanged.",
    );
    // An accepted chain is written whole, as the suggestion wrote it.
    const lines = configLines(withRule, order).filter((line) => line.changed);
    expect(lines.map((line) => line.text)).toEqual([
      "  csv_upload:",
      "  api:",
      "  domain: [source_priority, recency]",
    ]);
  });

  it("has nothing more to say once both parts are in the draft", () => {
    const order = answer.trust?.order.map((place) => place.source) ?? [];
    const done = suggest({ ...DEFAULT_RULES, domain: ["source_priority", "recency"] }, order);
    expect(done).toEqual({ rules: [], trust: null });
    // Another rule for the domain is answered again, from the draft as it is.
    expect(suggest({ ...DEFAULT_RULES, domain: "most_common" }, order).rules[0]?.current).toEqual([
      "most_common",
      "source_priority",
    ]);
  });

  // The statistics say what Meridian's own records say.
  it("reads statistics consistent with Meridian's records, and never a value", () => {
    const [salesforce, csv, api] = MERIDIAN_SOURCES;
    // Its names agree once cleaned: too few contests to suggest a name rule.
    expect(new Set(MERIDIAN_SOURCES.map((s) => s.clean.name)).size).toBe(1);
    expect(DATASET_CONTESTS.find((c) => c.field === "company_name")?.contested).toBeLessThan(
      MIN_CONTESTED,
    );
    // The API, newest, carries the domain the other two do not share.
    expect(
      [...MERIDIAN_SOURCES].sort((a, b) => a.updated.localeCompare(b.updated)).at(-1)?.key,
    ).toBe(api.key);
    expect(salesforce.clean.domain).toBe(csv.clean.domain);
    expect(api.clean.domain).not.toBe(salesforce.clean.domain);
    const agreement = (source: string) =>
      DATASET_STATS.find((s) => s.field === "domain" && s.source === source)?.agreement ?? 0;
    expect(agreement("api")).toBeLessThan(agreement("salesforce"));
    expect(agreement("api")).toBeLessThan(agreement("csv"));
    // No statistic is a value.
    for (const stat of DATASET_STATS)
      expect(Object.keys(stat).sort()).toEqual(["agreement", "field", "shared", "source", "valid"]);
    // The desk offers no `validated` rule, and the statistics never call for one.
    for (const rule of RULES) expect(rule.key).not.toBe("validated");
    for (const choice of ["recency", "most_common", "completeness", "source_priority"] as const)
      expect(() => suggest({ ...DEFAULT_RULES, phone_e164: choice }, DEFAULT_TRUST)).not.toThrow();
  });

  it("is er-ai's survivorship baseline, word for word", () => {
    expect(ER_AI).toContain(`pub const MIN_CONTESTED: i64 = ${String(MIN_CONTESTED)};`);
    expect(ER_AI).toContain(`const RECENCY_AGREES: f64 = ${String(RECENCY_AGREES)};`);
    expect(ER_AI).toContain(`const AGREEMENT_GAP: f64 = ${String(AGREEMENT_GAP)};`);
    expect(ER_AI).toContain(`const VALID_GAP: f64 = ${String(VALID_GAP)};`);
    const text = folded(ER_AI);
    for (const fragment of [
      "\"{}'s {attribute} agrees with another source {} of the time and {}'s {}{newest}: trust the source, not the date.\"",
      '", and the most recent record carries it only {}"',
      '"Where sources disagree on {attribute} ({} entities), the most recent record carries the value the other sources agree on {} of the time."',
      '"Ordered by how often each source\'s values agree with another source where source trust decides ({})."',
      '"{attribute}: {} {} against {} {}"',
      'chain.extend(["source_priority".to_string(), "recency".to_string()]);',
      'chain.extend(["recency".to_string(), "source_priority".to_string()]);',
    ])
      expect(text).toContain(fragment);
    // The sources are named by their config names, as the reasons name them.
    expect(Object.values(SOURCE_TOKEN)).toEqual(["salesforce", "csv_upload", "api"]);
  });

  it("is a public operation the API takes", () => {
    expect(doc.paths[SUGGEST_CALL.operation]?.[SUGGEST_CALL.method.toLowerCase()]).toBeDefined();
  });
});
