import { describe, expect, it } from "vitest";

import { DEMO_DATASETS } from "@/components/marketing/demo/story-model";
import { INDUSTRIES } from "@/components/marketing/pages/solutions-content";
import {
  KESTREL_EXAMPLE,
  MERIDIAN_EXAMPLE,
  NORA_EXAMPLE,
  type ExamplePair,
  type ExampleSource,
  type SceneExample,
} from "@/components/marketing/scene/examples";
import { MERIDIAN_THRESHOLDS } from "@/components/marketing/scene/meridian";
import { decide, matchProbability } from "@/components/marketing/scene/score";

/**
 * The records Home's dedupe close-up follows, one per dataset. The close-up
 * prints a score, a verdict and a golden record for whichever is selected,
 * and none of it is typed: these hold the data to the story it is drawn into.
 */
const EXAMPLES: readonly SceneExample[] = [MERIDIAN_EXAMPLE, NORA_EXAMPLE, KESTREL_EXAMPLE];

const score = (pair: ExamplePair) => matchProbability(pair.comparisons.map((c) => c.weight));

/** The value a comparison's field reads, by the label the evidence bar prints. */
const FIELD_KEY: Record<string, string> = {
  Name: "name",
  Email: "email",
  Phone: "phone",
  Address: "address",
  Domain: "domain",
  "Account ID": "account",
  "Date of birth": "born",
};

/** A cleaned address is "number · street · unit"; the number may be missing. */
function addressParts(clean: string) {
  const parts = clean.split(" · ");
  const number = /^\d/.test(parts[0] ?? "") ? (parts[0] ?? "") : "";
  return { number, street: (number ? parts[1] : parts[0]) ?? "" };
}

/** Whether `level` is a true description of the two records' values for `field`. */
function holds(level: string, field: string, a: ExampleSource, b: ExampleSource): boolean {
  const key = FIELD_KEY[field];
  if (!key) throw new Error(`no value behind the "${field}" comparison`);
  const [x, y] = [a.clean[key] ?? "", b.clean[key] ?? ""];
  switch (level) {
    case "exact":
      return x !== "" && x === y;
    case "exact once cleaned":
      return x !== "" && x === y && a.raw[key] !== b.raw[key];
    case "missing on one side":
      return (x === "") !== (y === "");
    case "different":
      return x !== "" && y !== "" && x !== y;
    case "similar spelling": {
      // A shared first word ("kestrel"), or the same letters once punctuation
      // goes ("meridiansupply" and "meridian-supply").
      const letters = (v: string) => v.replace(/[^a-z0-9]/g, "");
      return (
        x !== "" &&
        y !== "" &&
        x !== y &&
        (x.split(" ")[0] === y.split(" ")[0] || letters(x) === letters(y))
      );
    }
    case "same domain, different name": {
      const [xName, xDomain] = x.split("@");
      const [yName, yDomain] = y.split("@");
      return xDomain === yDomain && xName !== yName;
    }
    case "number and street agree": {
      const [p, q] = [addressParts(x), addressParts(y)];
      return p.number !== "" && p.number === q.number && p.street === q.street;
    }
    case "street agrees": {
      const [p, q] = [addressParts(x), addressParts(y)];
      return p.street !== "" && p.street === q.street && p.number !== q.number;
    }
    default:
      throw new Error(`no definition for the "${level}" level`);
  }
}

describe.each(EXAMPLES.map((example) => [example.name, example] as const))(
  "%s in the dedupe close-up",
  (_, example) => {
    const source = (key: string) => {
      const found = example.sources.find((s) => s.key === key);
      if (!found) throw new Error(`${example.name} has no ${key} record`);
      return found;
    };

    // The close-up's Review moment stamps a decision a person made, so the
    // close pair has to land inside the band, and the clear pair above it.
    it("puts its close pair in review and lets its clear pair join", () => {
      expect(decide(score(example.pairs.close), MERIDIAN_THRESHOLDS)).toBe("review");
      expect(decide(score(example.pairs.clear), MERIDIAN_THRESHOLDS)).toBe("join");
    });

    it("shows on each card values its records hold", () => {
      for (const field of example.shown) {
        for (const s of example.sources)
          expect(s.raw[field.key], `${s.key} ${field.key}`).toBeDefined();
      }
    });

    it("compares two of its own records in each pair", () => {
      for (const pair of [example.pairs.close, example.pairs.clear]) {
        expect(pair.between[0]).not.toBe(pair.between[1]);
        for (const key of pair.between) expect(source(key).key).toBe(key);
      }
    });

    // The bars name a level per field; the records beside them must bear it out.
    it("describes each comparison as the cleaned values bear it out", () => {
      for (const pair of [example.pairs.close, example.pairs.clear]) {
        const [a, b] = pair.between.map(source) as [ExampleSource, ExampleSource];
        for (const c of pair.comparisons) {
          expect(holds(c.level, c.field, a, b), `${a.key} ↔ ${b.key} ${c.field}`).toBe(true);
        }
      }
    });

    it("names, for each golden value, exactly the sources that hold it", () => {
      for (const value of example.golden) {
        const key = value.field.toLowerCase();
        for (const s of example.sources) {
          const has = s.raw[key] === value.value || s.clean[key] === value.value;
          expect(value.held.includes(s.key), `${value.field} / ${s.key}`).toBe(has);
        }
        expect(value.held, value.field).toContain(value.from);
      }
      // Field-level rules: the winners come from more than one source.
      expect(new Set(example.golden.map((v) => v.from)).size).toBeGreaterThan(1);
    });

    it("keeps each survivorship rule true of the records", () => {
      for (const value of example.golden) {
        const key = value.field.toLowerCase();
        if (value.rule === "the most recent value") {
          const latest = example.sources
            .filter((s) => s.raw[key])
            .sort((p, q) => q.updated.localeCompare(p.updated))[0];
          expect(latest?.key, value.field).toBe(value.from);
        }
        if (value.rule === "the most common value") {
          expect(value.held.length, value.field).toBeGreaterThan(1);
        }
      }
    });

    // An Account dataset holds a name, a domain, a phone and an address
    // (ACCOUNT_CANONICAL_ATTRIBUTES): a company is never matched on an email,
    // shown one, or given one (#1675). A person keeps theirs.
    it("matches, shows and holds only what its grain's dataset holds", () => {
      if (example.kind !== "company") return;
      const compared = [...example.pairs.close.comparisons, ...example.pairs.clear.comparisons];
      for (const field of ["Email", "Account ID"])
        expect(
          compared.map((c) => c.field),
          field,
        ).not.toContain(field);
      expect(example.shown.map((f) => f.key)).not.toContain("email");
      for (const s of example.sources) expect(Object.keys(s.raw), s.key).not.toContain("email");
      expect(example.golden.map((g) => g.field)).not.toContain("Email");
    });

    it("uses only fictional contact details", () => {
      const values = example.sources.flatMap((s) => [
        ...Object.values(s.raw),
        ...Object.values(s.clean),
      ]);
      for (const email of values.filter((v) => v.includes("@"))) {
        expect(email.toLowerCase()).toMatch(/@[a-z0-9.-]+\.example$/);
      }
      for (const s of example.sources) {
        for (const domain of [s.raw.domain, s.clean.domain].filter(Boolean)) {
          expect(domain?.toLowerCase(), s.key).toMatch(/^[a-z0-9.-]+\.example$/);
        }
      }
      for (const s of example.sources) {
        for (const phone of [s.raw.phone, s.clean.phone].filter(Boolean)) {
          expect(phone, s.key).toMatch(/555\D?01\d\d$/);
        }
      }
    });
  },
);

describe("Home 03's datasets and the close-up", () => {
  it("follow a record of each dataset's own grain", () => {
    for (const set of DEMO_DATASETS) expect(set.scene.kind, set.name).toBe(set.grain);
    expect(DEMO_DATASETS.map((set) => set.scene)).toEqual(EXAMPLES);
  });

  // The inspect dialog quotes the same records the close-up rolls clean.
  it("quote the example's own records in the inspect dialog", () => {
    for (const set of DEMO_DATASETS) {
      const raw = set.scene.sources.map((s) => s.raw);
      for (const name of set.example.before.split(" / ")) {
        expect(
          raw.some((r) => r.name.toUpperCase().startsWith(name.toUpperCase())),
          `${set.name}: ${name}`,
        ).toBe(true);
      }
      expect(
        raw.some((r) => Object.values(r).includes(set.example.identifier)),
        set.name,
      ).toBe(true);
    }
  });

  // Suppliers follows the manufacturing page's supplier: the same entity,
  // the same three systems, the same values where both show one.
  it("follow Kestrel Fasteners as the manufacturing page shows it", () => {
    const scene = INDUSTRIES.find((page) => page.slug === "manufacturing")?.scene;
    if (!scene) throw new Error("no manufacturing scene");
    expect([scene.resolved.entity, scene.resolved.name]).toEqual([
      KESTREL_EXAMPLE.entity,
      KESTREL_EXAMPLE.name,
    ]);
    expect(scene.records.map((r) => [r.source, r.name])).toEqual(
      KESTREL_EXAMPLE.sources.map((s) => [s.label, s.raw.name]),
    );
    // Where both show a value, it is the same value. (The page's purchasing
    // record shows an email, which an account does not hold: #1675.)
    const key: Record<string, string> = { Website: "domain", Phone: "phone" };
    for (const [index, record] of scene.records.entries()) {
      const raw = KESTREL_EXAMPLE.sources[index]?.raw as Record<string, string> | undefined;
      const field = key[record.label];
      if (field && raw) expect(raw[field], record.label).toBe(record.value);
    }
  });
});
