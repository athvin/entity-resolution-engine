import { describe, expect, it } from "vitest";

import { cadence, sporadicOffsets } from "@/components/marketing/demo/flow-keyframes";

/**
 * The home pipeline's records used to leave every source at the same instant.
 * Each path now gets its own phase and each record a jitter, without losing the
 * one property the trail needs: a record and its transmitted light share a key,
 * so they must share an arrival.
 */
describe("sporadic record arrivals", () => {
  const duration = 6000;

  it("is stable for a key, so a record and its light keep one clock", () => {
    expect(sporadicOffsets("M0 0 V100|0|0.98|6000", 4, duration)).toEqual(
      sporadicOffsets("M0 0 V100|0|0.98|6000", 4, duration),
    );
  });

  it("gives each source path its own timing", () => {
    const a = sporadicOffsets("M10 0 V100|0|0.98|6000", 4, duration);
    const b = sporadicOffsets("M80 0 V100|0|0.98|6000", 4, duration);
    expect(a[0]).not.toBeCloseTo(b[0] ?? 0, 0);
  });

  it("stays within one cycle and does not space records evenly", () => {
    const offsets = sporadicOffsets("M10 0 V100|0|0.98|6000", 4, duration);
    for (const offset of offsets) {
      expect(offset).toBeGreaterThanOrEqual(0);
      expect(offset).toBeLessThan(duration);
    }
    const sorted = [...offsets].sort((x, y) => x - y);
    const gaps = sorted.map(
      (v, i) => ((sorted[(i + 1) % sorted.length] ?? 0) - v + duration) % duration,
    );
    expect(new Set(gaps.map((g) => Math.round(g))).size).toBeGreaterThan(1);
    // Jitter is bounded, so two records on one path never share a position.
    for (const gap of gaps) expect(gap).toBeGreaterThan(0.25 * (duration / 4));
  });

  it("handles a single record and an empty stream", () => {
    expect(sporadicOffsets("k", 1, duration)).toHaveLength(1);
    expect(sporadicOffsets("k", 0, duration)).toEqual([]);
  });

  it("gives each source its own pace, so no two loop in step", () => {
    const keys = ["M10 0 V100", "M80 0 V100", "M150 0 V100", "M220 0 V100"].map(
      (d) => `${d}|0|0.98|6000`,
    );
    const paces = keys.map(cadence);
    for (const pace of paces) {
      expect(pace).toBeGreaterThanOrEqual(0.75);
      expect(pace).toBeLessThan(1.35);
    }
    expect(new Set(paces.map((p) => p.toFixed(3))).size).toBe(keys.length);
    expect(cadence(keys[0] ?? "")).toBe(cadence(keys[0] ?? ""));
  });
});
