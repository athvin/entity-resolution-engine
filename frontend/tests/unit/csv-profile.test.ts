import { describe, expect, it } from "vitest";

import {
  ACCOUNT_CANONICAL_ATTRIBUTES,
  CANONICAL_ATTRIBUTES,
  canonicalAttributes,
  parseCsv,
  profileRows,
} from "@/lib/domain/csv-profile";

const CSV = `erp_id,fname,lname,email_address,zip,last_modified
1,Ada,Lovelace,ada@example.com,94103,2026-01-01
2,Grace,,grace@example.com,,2026-01-02
3,"Alan, M",Turing,,94104,2026-01-03
`;

describe("csv parsing", () => {
  it("handles quoted fields with embedded commas", () => {
    const rows = parseCsv(CSV);
    expect(rows[3]?.[1]).toBe("Alan, M");
    expect(rows).toHaveLength(4);
  });

  it("profiles fill rates and samples", () => {
    const { columns, rowCount } = profileRows(parseCsv(CSV));
    expect(rowCount).toBe(3);
    const lname = columns.find((column) => column.name === "lname");
    expect(lname?.fillRate).toBeCloseTo(2 / 3);
    expect(columns.find((column) => column.name === "email_address")?.samples).toContain(
      "ada@example.com",
    );
  });
});

describe("account entity-type mapping", () => {
  it("selects the canonical attribute set per entity type", () => {
    expect(canonicalAttributes()).toBe(CANONICAL_ATTRIBUTES);
    expect(canonicalAttributes("person")).toBe(CANONICAL_ATTRIBUTES);
    expect(canonicalAttributes("account")).toBe(ACCOUNT_CANONICAL_ATTRIBUTES);
    expect(canonicalAttributes("account")).toContain("company_name");
    expect(canonicalAttributes("account")).toContain("domain");
    expect(canonicalAttributes("account")).not.toContain("given_name");
  });
});
