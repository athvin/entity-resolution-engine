import { describe, expect, it } from "vitest";

import {
  chunkRecordKeys,
  namesByKey,
  pairTitle,
  RECORD_LOOKUP_LIMIT,
} from "@/lib/domain/record-names";

describe("chunkRecordKeys", () => {
  it("keeps every key when there are more than the server answers at once", () => {
    const keys = Array.from({ length: 120 }, (_, index) => `crm:C-${String(index)}`);
    const chunks = chunkRecordKeys(keys);
    expect(chunks.map((chunk) => chunk.length)).toEqual([50, 50, 20]);
    expect(chunks.flat()).toEqual(keys);
    expect(Math.max(...chunks.map((chunk) => chunk.length))).toBeLessThanOrEqual(
      RECORD_LOOKUP_LIMIT,
    );
  });

  it("drops duplicates, nulls and empty keys", () => {
    expect(chunkRecordKeys(["a", null, "b", "a", "", undefined, "c"])).toEqual([["a", "b", "c"]]);
  });

  it("leaves earlier chunks unchanged when keys are appended", () => {
    const first = Array.from({ length: 60 }, (_, index) => `k${String(index)}`);
    const before = chunkRecordKeys(first);
    const after = chunkRecordKeys([...first, "new-1", "new-2"]);
    expect(after[0]).toEqual(before[0]);
    expect(after[1]).toEqual([...(before[1] ?? []), "new-1", "new-2"]);
  });

  it("answers no chunks for no keys", () => {
    expect(chunkRecordKeys([])).toEqual([]);
  });
});

describe("namesByKey", () => {
  it("names people and companies, and leaves out records with no name", () => {
    const people = namesByKey(
      [
        { record_key: "crm:1", attributes: { given_name: "Ada", family_name: "Lovelace" } },
        { record_key: "crm:2", attributes: { email: "x@example.test" } },
      ],
      "person",
    );
    expect(people.get("crm:1")).toBe("Ada Lovelace");
    expect(people.has("crm:2")).toBe(false);

    const companies = namesByKey(
      [{ record_key: "sf:1", attributes: { company_name: "Meridian Supply" } }],
      "account",
    );
    expect(companies.get("sf:1")).toBe("Meridian Supply");
  });
});

describe("pairTitle", () => {
  it("says a shared name once", () => {
    expect(pairTitle("Meridian Supply", "Meridian Supply")).toBe("Meridian Supply");
  });

  it("shows both names when they differ", () => {
    expect(pairTitle("Bob Lovelace", "Robert Lovelace")).toBe("Bob Lovelace · Robert Lovelace");
  });

  it("shows the one name it has", () => {
    expect(pairTitle("Bob Lovelace", undefined)).toBe("Bob Lovelace");
    expect(pairTitle("", "Robert Lovelace")).toBe("Robert Lovelace");
  });

  it("is empty when neither is known", () => {
    expect(pairTitle(undefined, undefined)).toBe("");
  });
});
