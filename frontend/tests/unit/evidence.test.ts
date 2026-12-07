import { describe, expect, it } from "vitest";

import { describeRow, parseEvidence } from "@/lib/domain/evidence";

const BLOB = {
  gamma_email: 2,
  mw_email: 4.1,
  gamma_birth_date: 0,
  mw_birth_date: -2.3,
  gamma_family_name: 2,
  mw_family_name: 1.8,
  mw_tf_adj_family_name: 0.4,
  match_weight: 4.0,
};

describe("evidence parsing", () => {
  it("folds the flat blob into per-comparison rows, largest magnitude first", () => {
    const evidence = parseEvidence(BLOB);
    expect(evidence.totalWeight).toBe(4.0);
    expect(evidence.rows.map((row) => row.column)).toEqual(["email", "birth_date", "family_name"]);
  });

  it("folds tf adjustments into the column weight", () => {
    const family = parseEvidence(BLOB).rows.find((row) => row.column === "family_name");
    expect(family?.weight).toBeCloseTo(2.2);
    expect(family?.supports).toBe(true);
  });

  it("marks negative weights as arguing against", () => {
    const birth = parseEvidence(BLOB).rows.find((row) => row.column === "birth_date");
    if (!birth) throw new Error("birth_date row missing");
    expect(birth.supports).toBe(false);
    expect(describeRow(birth)).toBe("birth date: disagree — argues against (-2.3)");
  });

  it("says how much of a weight is the value's rarity, and which way it moved", () => {
    const family = parseEvidence(BLOB).rows.find((row) => row.column === "family_name");
    if (!family) throw new Error("family_name row missing");
    expect(family.tfAdjustment).toBeCloseTo(0.4);
    expect(describeRow(family)).toBe(
      "family name: agree — supports the match (+2.2, +0.4 of it because the value is uncommon)",
    );
    const common = parseEvidence({ gamma_city: 1, mw_city: 2.0, mw_tf_adj_city: -1.5 }).rows[0];
    if (!common) throw new Error("city row missing");
    expect(describeRow(common)).toBe(
      "city: agree — supports the match (+0.5, -1.5 of it because the value is common)",
    );
  });

  it("calls the top level of a two-level comparison agreement, not partial", () => {
    // family_name is `levels: [exact, null]`: one non-null level, gamma 1 is exact.
    const exact = parseEvidence({ gamma_family_name: 1, mw_family_name: 3.2 }).rows[0];
    if (!exact) throw new Error("row missing");
    expect(describeRow(exact)).toBe("family name: agree — supports the match (+3.2)");
  });

  it("says a blank side is no evidence either way, never a disagreement", () => {
    const blank = parseEvidence({ gamma_phone: -1, mw_phone: 0 }).rows[0];
    if (!blank) throw new Error("row missing");
    expect(describeRow(blank)).toBe("phone: one side is blank — no evidence either way (+0.0)");
  });

  it("tolerates an empty or missing blob", () => {
    expect(parseEvidence(null).rows).toEqual([]);
    expect(parseEvidence({}).totalWeight).toBeNull();
  });

  it("ignores junk values without crashing", () => {
    const evidence = parseEvidence({ mw_email: "not-a-number", gamma_email: 2 });
    expect(evidence.rows).toHaveLength(1);
    expect(evidence.rows[0]?.weight).toBe(0);
  });
});
