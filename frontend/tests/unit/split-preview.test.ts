import { describe, expect, it } from "vitest";

import {
  arrivals,
  departures,
  representative,
  splitPreview,
} from "@/lib/domain/split-preview";
import { describeEntityEvent, formatKeys } from "@/lib/domain/entity-events";

const MEMBERS = ["webforms:W-1", "crm:C-1", "billing:B-1"];

describe("representative", () => {
  it("is the lexically smallest member not being split off, as the server picks it", () => {
    expect(representative(MEMBERS, new Set(["webforms:W-1"]))).toBe("billing:B-1");
    expect(representative(MEMBERS, new Set(["billing:B-1"]))).toBe("crm:C-1");
    expect(representative(["a"], new Set(["a"]))).toBeNull();
  });
});

describe("splitPreview", () => {
  it("says nothing until a record is ticked", () => {
    expect(splitPreview(MEMBERS, new Set())).toBeNull();
  });

  it("names the count, the anchor and who stays, before anything is sent", () => {
    expect(splitPreview(MEMBERS, new Set(["webforms:W-1"]))).toBe(
      "1 record will leave this entity. A never-match rule will keep it apart from billing:B-1, which stays with 1 other.",
    );
    expect(splitPreview(MEMBERS, new Set(["webforms:W-1", "crm:C-1"]))).toBe(
      "2 records will leave this entity. 2 never-match rules will keep each apart from billing:B-1, which stays.",
    );
  });

  it("refuses to split every record off", () => {
    expect(splitPreview(MEMBERS, new Set(MEMBERS))).toBe(
      "At least one record has to stay in this entity.",
    );
  });
});

describe("departures and arrivals", () => {
  it("read what changed between two reads, in order", () => {
    expect(departures(MEMBERS, ["crm:C-1", "billing:B-1"])).toEqual(["webforms:W-1"]);
    expect(arrivals(["crm:C-1"], ["crm:C-1", "billing:B-9", "crm:C-7"])).toEqual([
      "billing:B-9",
      "crm:C-7",
    ]);
    expect(departures(MEMBERS, MEMBERS)).toEqual([]);
  });
});

describe("formatKeys", () => {
  it("lists a few keys and counts the rest", () => {
    expect(formatKeys([])).toBe("");
    expect(formatKeys(["a"])).toBe("a");
    expect(formatKeys(["a", "b"])).toBe("a and b");
    expect(formatKeys(["a", "b", "c"])).toBe("a, b and c");
    expect(formatKeys(["a", "b", "c", "d", "e"])).toBe("a, b, c and 2 more");
  });
});

describe("describeEntityEvent", () => {
  const event = (event_type: string, details: unknown) => ({ event_type, details });

  it("says what each reconciler event did, with its records", () => {
    expect(describeEntityEvent(event("created", { member_keys: ["crm:1", "web:2"] }))).toBe(
      "Created with crm:1 and web:2",
    );
    expect(describeEntityEvent(event("member_added", { member_keys: ["web:2"] }))).toBe(
      "web:2 joined",
    );
    expect(
      describeEntityEvent(event("member_removed", { member_keys: ["web:2"], cause: "recluster" })),
    ).toBe("web:2 left when the records were re-clustered");
    expect(
      describeEntityEvent(event("split", { member_keys: ["web:2"], split_from: "01jm0e000003" })),
    ).toBe("Split off from 01jm0e000003, with web:2");
    expect(
      describeEntityEvent(event("merged", { member_keys: ["crm:1"], merged_into: "01jm0e000009" })),
    ).toBe("crm:1 merged into 01jm0e000009");
    expect(describeEntityEvent(event("retired", { member_keys: ["crm:1"] }))).toBe(
      "Retired, after crm:1 moved to other entities",
    );
  });

  it("does not guess at details it was not given, or a type it does not know", () => {
    expect(describeEntityEvent(event("created", {}))).toBe("Created");
    expect(describeEntityEvent(event("member_added", null))).toBe("A record joined");
    expect(describeEntityEvent(event("edges_cut", {}))).toBe("edges cut");
  });
});
