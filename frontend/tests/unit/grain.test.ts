import { describe, expect, it } from "vitest";

import { goldenRecordLabel, grainOf, grainPromise } from "@/lib/domain/grain";

describe("a dataset's grain", () => {
  it("reads from the entity type, defaulting to person like the backend", () => {
    expect(grainOf("account")).toBe("account");
    expect(grainOf("person")).toBe("person");
    expect(grainOf(undefined)).toBe("person");
    expect(grainOf("widget")).toBe("person");
  });

  it("says what one golden record is", () => {
    expect(goldenRecordLabel("account")).toBe("One golden record per account");
    expect(goldenRecordLabel("person")).toBe("One golden record per person");
  });

  it("states what a source must deliver, naming the keys the check reads", () => {
    expect(grainPromise("account")).toContain("one row per account");
    expect(grainPromise("account")).toContain("domain, then company name");
    expect(grainPromise("person")).toContain("by email");
  });
});
