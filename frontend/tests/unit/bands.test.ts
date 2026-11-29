import { describe, expect, it } from "vitest";

import {
  bandOf,
  bandSentence,
  scaleFloor,
  scalePosition,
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
