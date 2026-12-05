import { describe, expect, it } from "vitest";

import { DEFAULT_VOLUME_POSITION, volumeAtPosition } from "@/components/marketing/demo/story-model";
import { sliderToRecords } from "@/lib/pricing/calculator";
import { PRICING_CONFIG } from "@/lib/pricing/config";

/**
 * Home's volume is the pricing unit — records across your sources — so it is
 * /pricing's own slider: the same range, the same scale, the same rounding.
 * A count the visitor sets on home is one /pricing can open on (#1624).
 */
describe("home's record count", () => {
  it("is /pricing's slider: the same range and the same scale", () => {
    expect(volumeAtPosition(0)).toBe(PRICING_CONFIG.SLIDER_MIN_RECORDS);
    expect(volumeAtPosition(100)).toBe(PRICING_CONFIG.SLIDER_MAX_RECORDS);
    for (const step of [0, 125, 400, 500, 706, 1000]) {
      expect(volumeAtPosition((step / PRICING_CONFIG.SLIDER_STEPS) * 100), String(step)).toBe(
        sliderToRecords(step),
      );
    }
  });

  it("opens on 100,000 records", () => {
    expect(volumeAtPosition(DEFAULT_VOLUME_POSITION)).toBe(100_000);
  });
});
