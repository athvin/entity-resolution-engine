import { describe, expect, it } from "vitest";

import { memberFilterParam } from "@/lib/domain/group-filters";

describe("memberFilterParam", () => {
  it("seeds the member filter from one ?member= value, trimmed", () => {
    expect(memberFilterParam(" crm:42 ")).toBe("crm:42");
  });

  it("is empty for a missing, repeated or oversized value", () => {
    expect(memberFilterParam(undefined)).toBe("");
    expect(memberFilterParam(["crm:1", "crm:2"])).toBe("");
    expect(memberFilterParam("x".repeat(513))).toBe("");
  });
});
