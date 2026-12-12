import { describe, expect, it } from "vitest";

import { MERIDIAN_ENTITY, MERIDIAN_NAME } from "@/components/marketing/scene/meridian";
import { DEMO_DATASETS, SOURCE_NAMES } from "@/components/marketing/demo/story-model";

/**
 * Home's chapter 03 datasets. A dataset resolves exactly one kind of record,
 * fixed when it is created, and the product has two: person and account
 * (tests/verified-features.ts, "People and companies"). A dataset the product
 * could not hold is a claim the page cannot make.
 */
describe("home's demo datasets", () => {
  it("are datasets a buyer recognises, each one of the product's two grains", () => {
    expect(DEMO_DATASETS.map((set) => [set.name, set.grain])).toEqual([
      ["Accounts", "company"],
      ["Customers", "person"],
      ["Suppliers", "company"],
    ]);
  });

  it("each says what one golden record stands for", () => {
    for (const set of DEMO_DATASETS) {
      const singular = set.name.toLowerCase().replace(/s$/, "");
      expect(set.grainLine, set.name).toBe(`One golden record per ${singular}`);
    }
  });

  // The page opens on the company every marketing scene follows, so the
  // default dataset's golden card, the dedupe close-up and the hero agree.
  it("opens on Accounts, whose golden record is Meridian Supply", () => {
    const first = DEMO_DATASETS[0];
    expect(first.example.golden).toBe(MERIDIAN_NAME);
    expect(first.example.entity).toBe(MERIDIAN_ENTITY);
  });

  it("follows a fictional record per dataset, each its own entity", () => {
    const entities = DEMO_DATASETS.map((set) => set.example.entity);
    expect(new Set(entities).size).toBe(entities.length);
    for (const set of DEMO_DATASETS) {
      expect(set.example.entity, set.name).toMatch(/^E-\d{4}$/);
      const values = Object.values(set.example).join(" ");
      for (const email of values.match(/\S+@\S+/g) ?? []) {
        expect(email, set.name).toMatch(/@[a-z0-9.-]+\.example$/);
      }
    }
  });

  it("assigns each dataset sources the picker offers", () => {
    for (const set of DEMO_DATASETS) {
      expect(set.sources.length, set.name).toBeGreaterThan(0);
      for (const index of set.sources) expect(SOURCE_NAMES[index], set.name).toBeDefined();
    }
  });
});
