import { describe, expect, it } from "vitest";

import { ROLE_RANK, rolesAtLeast } from "@/lib/domain/roles";

describe("ROLE_RANK", () => {
  it("orders viewer below steward below admin", () => {
    expect(ROLE_RANK.viewer).toBeLessThan(ROLE_RANK.steward);
    expect(ROLE_RANK.steward).toBeLessThan(ROLE_RANK.admin);
  });
});

describe("rolesAtLeast", () => {
  it("is every role at or above the minimum", () => {
    expect(rolesAtLeast("viewer")).toEqual(["viewer", "steward", "admin"]);
    expect(rolesAtLeast("steward")).toEqual(["steward", "admin"]);
    expect(rolesAtLeast("admin")).toEqual(["admin"]);
  });
});
