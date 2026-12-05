/**
 * The free plan's size is written twice: er-server enforces it
 * (`FREE_PLAN_RECORDS` in rust/crates/er-server/src/lib.rs) and the pricing
 * config states it for the pages that promise it (#1619, #1632). The owner's
 * promise is the pricing page's, so the two must not drift apart.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { describe, expect, it } from "vitest";

import { PRICING_CONFIG } from "@/lib/pricing/config";

const LIB_RS = join(__dirname, "..", "..", "..", "rust", "crates", "er-server", "src", "lib.rs");

describe("the free plan", () => {
  it("is the same number of records in er-server and the pricing config", () => {
    const source = readFileSync(LIB_RS, "utf8");
    const declared = /pub const FREE_PLAN_RECORDS: i64 = ([\d_]+);/.exec(source)?.[1];
    expect(declared, "er-server declares FREE_PLAN_RECORDS").toBeDefined();
    expect(Number(declared?.replaceAll("_", ""))).toBe(PRICING_CONFIG.FREE_PLAN_RECORDS);
  });
});
