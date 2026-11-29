import { describe, expect, it } from "vitest";

import {
  bandCounts,
  bandDelta,
  bandOf,
  bandSentence,
  bandShift,
  scaleFloor,
  scalePosition,
  thresholdChange,
  thresholdLabel,
} from "@/lib/domain/bands";

const T = { review_low: 0.8, auto_merge: 0.95 };

describe("bandOf", () => {
  it("places a pair by its raw probability, inclusive at each threshold", () => {
    expect(bandOf(0.7999, T)).toBe("apart");
    expect(bandOf(0.8, T)).toBe("decide");
    expect(bandOf(0.9499, T)).toBe("decide");
    expect(bandOf(0.95, T)).toBe("join");
  });

  it("does not let the displayed integer move a pair across a threshold", () => {
    // 0.796 displays as 79%, and 79% sits below an 80% threshold: apart.
    expect(bandOf(0.796, T)).toBe("apart");
  });
});

describe("bandSentence", () => {
  it("says why the engine is asking, in the pair's own numbers", () => {
    expect(bandSentence(0.93, "93%", T)).toBe(
      "93%: just below your auto-merge threshold of 95%; that's why it's asking you.",
    );
    expect(bandSentence(0.82, "82%", T)).toBe(
      "82%: just above your review threshold of 80%; close enough to ask you rather than leave it apart.",
    );
    expect(bandSentence(0.87, "87%", { review_low: 0.7, auto_merge: 0.95 })).toBe(
      "87%: between your review threshold (70%) and auto-merge (95%), so a person decides.",
    );
  });

  it("says so when a pair sits outside the review band", () => {
    expect(bandSentence(0.97, "97%", T)).toContain("joins without asking");
    expect(bandSentence(0.6, "60%", T)).toContain("stays apart without asking");
  });
});

describe("the scale", () => {
  it("labels a threshold as the product shows it", () => {
    expect(thresholdLabel(0.95)).toBe("95%");
    expect(thresholdLabel(0.8)).toBe("80%");
  });

  it("starts a round tenth under the review threshold, at most at 0.5", () => {
    expect(scaleFloor(T)).toBe(0.5);
    expect(scaleFloor({ review_low: 0.55, auto_merge: 0.9 })).toBe(0.4);
  });

  it("places a probability along it, clamped to its ends", () => {
    expect(scalePosition(0.75, 0.5)).toBe(50);
    expect(scalePosition(0.2, 0.5)).toBe(0);
    expect(scalePosition(1.2, 0.5)).toBe(100);
  });
});

// The config studio's consequences (#1349): what each band gains or loses when
// a threshold moves, counted from the sample the histogram draws.
const PUBLISHED = { review_low: 0.6, auto_merge: 0.95 };
const SAMPLE = [0.55, 0.6, 0.62, 0.8, 0.94, 0.95, 0.96, 0.97, 0.99];

describe("bandCounts", () => {
  it("counts an empty sample as nothing in every band", () => {
    expect(bandCounts([], PUBLISHED)).toEqual({ apart: 0, decide: 0, join: 0 });
  });

  it("counts each pair once, inclusive at each threshold", () => {
    expect(bandCounts(SAMPLE, PUBLISHED)).toEqual({ apart: 1, decide: 4, join: 4 });
    // Raising auto-merge to 0.97 moves 0.95 and 0.96 into review.
    expect(bandCounts(SAMPLE, { ...PUBLISHED, auto_merge: 0.97 })).toEqual({
      apart: 1,
      decide: 6,
      join: 2,
    });
  });
});

describe("bandDelta", () => {
  it("says a band is unchanged rather than printing a zero", () => {
    expect(bandDelta(4, 4)).toBe("as published");
  });

  it("names the direction and drops the sign", () => {
    expect(bandDelta(6, 4)).toBe("≈2 more than published");
    expect(bandDelta(2, 4)).toBe("≈2 fewer than published");
  });
});

describe("thresholdChange", () => {
  it("restates both thresholds in the sliders' unit, naming the one left alone", () => {
    expect(thresholdChange(PUBLISHED, { ...PUBLISHED, auto_merge: 0.97 })).toBe(
      "Review from 0.60, unchanged; auto-merge at 0.95 → 0.97.",
    );
    expect(thresholdChange(PUBLISHED, { review_low: 0.55, auto_merge: 0.9 })).toBe(
      "Review from 0.60 → 0.55; auto-merge at 0.95 → 0.90.",
    );
  });
});

describe("bandShift", () => {
  const before = bandCounts(SAMPLE, PUBLISHED);

  it("has nothing to say about an empty sample", () => {
    expect(bandShift(0, before, before)).toBeNull();
  });

  it("says so when no pair changes band", () => {
    expect(bandShift(SAMPLE.length, before, before)).toBe(
      "None of the 9 recently scored pairs changes band.",
    );
    expect(bandShift(1, before, before)).toBe("None of the 1 recently scored pair changes band.");
  });

  it("names every band that moved, in scale order", () => {
    const after = bandCounts(SAMPLE, { ...PUBLISHED, auto_merge: 0.97 });
    expect(bandShift(SAMPLE.length, after, before)).toBe(
      "Of the 9 recently scored pairs, ≈2 more come to review and ≈2 fewer join without asking.",
    );
    const wider = bandCounts(SAMPLE, { review_low: 0.5, auto_merge: 0.97 });
    expect(bandShift(SAMPLE.length, wider, before)).toBe(
      "Of the 9 recently scored pairs, ≈1 fewer stays apart, ≈3 more come to review and ≈2 fewer join without asking.",
    );
  });
});
