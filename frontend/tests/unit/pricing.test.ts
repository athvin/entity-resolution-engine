import { describe, expect, it } from "vitest";

import {
  formatCompactRecords,
  formatRecords,
  formatUsd,
  parseRecords,
  recordsToSlider,
  sliderToRecords,
} from "@/lib/pricing/calculator";
import { PRICING_CONFIG, type PricingConfig } from "@/lib/pricing/config";
import { publishedGrid } from "@/lib/pricing/estimate";

describe("input validation", () => {
  it("rejects input that is empty, zero, negative, fractional or not a number", () => {
    expect(parseRecords("")).toEqual({ ok: false, error: "empty" });
    expect(parseRecords("  ")).toEqual({ ok: false, error: "empty" });
    expect(parseRecords("0")).toEqual({ ok: false, error: "zero" });
    expect(parseRecords("-5")).toEqual({ ok: false, error: "negative" });
    expect(parseRecords("1.5")).toEqual({ ok: false, error: "not-an-integer" });
    expect(parseRecords("abc")).toEqual({ ok: false, error: "not-a-number" });
    expect(parseRecords("1e6")).toEqual({ ok: false, error: "not-a-number" });
    expect(parseRecords("99999999999999999999")).toEqual({ ok: false, error: "not-an-integer" });
  });

  it("accepts thousands separators and spaces", () => {
    expect(parseRecords("1,000,000")).toEqual({ ok: true, records: 1_000_000 });
    expect(parseRecords(" 300 001 ")).toEqual({ ok: true, records: 300_001 });
    expect(parseRecords("1")).toEqual({ ok: true, records: 1 });
  });
});

describe("the logarithmic slider", () => {
  it("spans 10,000 to 25,000,000", () => {
    expect(sliderToRecords(0)).toBe(10_000);
    expect(sliderToRecords(PRICING_CONFIG.SLIDER_STEPS)).toBe(25_000_000);
    expect(sliderToRecords(-10)).toBe(10_000);
    expect(sliderToRecords(5_000)).toBe(25_000_000);
  });

  it("round-trips a position through a record count", () => {
    for (const position of [0, 137, 500, 812, 1_000]) {
      expect(Math.abs(recordsToSlider(sliderToRecords(position)) - position)).toBeLessThanOrEqual(
        1,
      );
    }
  });

  it("clamps record counts outside its range", () => {
    expect(recordsToSlider(1)).toBe(0);
    expect(recordsToSlider(99_000_000)).toBe(PRICING_CONFIG.SLIDER_STEPS);
  });

  it("lands on round numbers", () => {
    expect(sliderToRecords(500) % 1_000).toBe(0);
  });
});

describe("the generated reference grid", () => {
  it("shows the free plan, each paid tier and the custom examples", () => {
    const rows = publishedGrid(false, "perYear");
    expect(rows.map((row) => row.label)).toEqual([
      "Free",
      "Standard",
      "Professional",
      "Enterprise",
      "5M records",
      "10M records",
      "25M records",
    ]);
    expect(rows[0]?.cells).toEqual({ monthly: 0, yearly: 0, twoYear: 0, threeYear: 0 });
    expect(rows[2]?.cells).toEqual({
      monthly: 540_000,
      yearly: 450_000,
      twoYear: 450_000,
      threeYear: 360_000,
    });
    expect(rows[4]?.cells.yearly).toBeNull();
  });

  it("selects the estimate for the requested metric and support", () => {
    expect(publishedGrid(true, "dueAtSignup")[2]?.cells.monthly).toBe(96_750);
    expect(publishedGrid(true, "perMonth")[2]?.cells.monthly).toBe(51_750);
  });
});

describe("formatting", () => {
  it("shows cents only when there are any", () => {
    expect(formatUsd(450_000)).toBe("$4,500");
    expect(formatUsd(51_750)).toBe("$517.50");
  });

  it("rounds to the nearest dollar, halves up, when cents are hidden", () => {
    const config: PricingConfig = { ...PRICING_CONFIG, SHOW_CENTS_WHEN_FRACTIONAL: false };
    expect(formatUsd(51_750, config)).toBe("$518");
    expect(formatUsd(51_749, config)).toBe("$517");
  });

  it("formats record counts", () => {
    expect(formatRecords(2_500_000)).toBe("2,500,000");
    expect(formatCompactRecords(2_500_000)).toBe("2.5M");
    expect(formatCompactRecords(300_000)).toBe("300K");
  });
});
