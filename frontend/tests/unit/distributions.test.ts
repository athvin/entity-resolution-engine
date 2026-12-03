import { describe, expect, it } from "vitest";

import {
  histogramBands,
  pairsAtLeast,
  rebucket,
  sizeBands,
  storedPairs,
  type ScoreBucket,
} from "@/lib/domain/distributions";

/** The server's hundred buckets, with `pairs` at the given bucket indexes. */
function histogram(at: Record<number, number>): ScoreBucket[] {
  return Array.from({ length: 100 }, (_, i) => ({
    lower: i / 100,
    upper: (i + 1) / 100,
    pairs: at[i] ?? 0,
  }));
}

describe("the score histogram (#1523)", () => {
  const scores = histogram({ 61: 2, 80: 3, 94: 1, 95: 4, 99: 6 });

  it("counts every stored pair, and those at or above a threshold", () => {
    expect(storedPairs(scores)).toBe(16);
    expect(pairsAtLeast(scores, 0.95)).toBe(10);
    // A float threshold an edge's last bit away from the bucket still counts it.
    expect(pairsAtLeast(scores, 0.9500000000000001)).toBe(10);
    expect(pairsAtLeast(scores, 0.96)).toBe(6);
  });

  it("splits the stored pairs into the three bands exactly", () => {
    expect(histogramBands(scores, { review_low: 0.6, auto_merge: 0.95 })).toEqual({
      apart: 0,
      decide: 6,
      join: 10,
    });
    expect(histogramBands(scores, { review_low: 0.81, auto_merge: 0.99 })).toEqual({
      apart: 5,
      decide: 5,
      join: 6,
    });
  });

  it("sums hundredths into a chart's coarser bars, leaving out what is below it", () => {
    // 0.50 … 1.00 in 25 bars of 0.02: bucket 61 → bar 5, 80 → 15, 94 and 95
    // → 22, 99 → 24.
    const bars = rebucket(scores, 0.5, 25);
    expect(bars).toHaveLength(25);
    expect(bars[5]).toBe(2);
    expect(bars[15]).toBe(3);
    expect(bars[22]).toBe(5);
    expect(bars[24]).toBe(6);
    expect(bars.reduce((a, b) => a + b, 0)).toBe(16);
    expect(rebucket(histogram({ 10: 7 }), 0.5, 25).every((bar) => bar === 0)).toBe(true);
  });
});

describe("the cluster sizes (#1523)", () => {
  it("bands the groups by size and counts the records left alone", () => {
    const { singletons, bands, largest } = sizeBands([
      { size: 1, entities: 394 },
      { size: 2, entities: 59 },
      { size: 3, entities: 30 },
      { size: 4, entities: 15 },
      { size: 5, entities: 7 },
      { size: 9, entities: 2 },
      { size: 65, entities: 1 },
    ]);
    expect(singletons).toBe(394);
    expect(largest).toBe(65);
    expect(bands).toEqual([
      { label: "2", entities: 59, records: 118 },
      { label: "3", entities: 30, records: 90 },
      { label: "4", entities: 15, records: 60 },
      { label: "5–9", entities: 9, records: 53 },
      { label: "10+", entities: 1, records: 65 },
    ]);
  });

  it("keeps every band when the corpus has no groups", () => {
    const { singletons, bands, largest } = sizeBands([{ size: 1, entities: 10 }]);
    expect(singletons).toBe(10);
    expect(largest).toBeNull();
    expect(bands.map((band) => band.entities)).toEqual([0, 0, 0, 0, 0]);
  });
});
