import type { Thresholds } from "./config";

/**
 * The three bands a scored pair falls into, from the dataset's two published
 * thresholds (design §5.3, §5.6):
 *
 * - below `review_low`, the pair **stays apart**;
 * - from `review_low` up to `auto_merge`, **you decide**: it is the review queue;
 * - from `auto_merge` up, it **joins** without asking.
 *
 * Comparisons use the raw match probability, as the engine's do
 * (`Confidence::meets`); only the words use the displayed integer. So a pair
 * shown as 79% when the threshold is 80% is correctly below it, and the
 * sentence never contradicts the scale.
 */

export type Band = "apart" | "decide" | "join";

export const BAND_LABEL: Record<Band, string> = {
  apart: "stays apart",
  decide: "you decide",
  join: "joins",
};

/** Which band a raw match probability falls in. */
export function bandOf(probability: number, thresholds: Thresholds): Band {
  if (probability >= thresholds.auto_merge) return "join";
  if (probability >= thresholds.review_low) return "decide";
  return "apart";
}

/** A threshold as the product shows it: `0.95` → "95%". */
export function thresholdLabel(threshold: number): string {
  return `${String(Math.round(threshold * 100))}%`;
}

/** How close counts as "just" above or below a threshold, in probability. */
const NEAR = 0.05;

/**
 * The design doc's sentence, in this pair's real numbers: why the engine is
 * asking, said from where the pair sits. `shown` is the pair's own displayed
 * confidence ("93%"), the same string the rest of the screen uses.
 */
export function bandSentence(probability: number, shown: string, thresholds: Thresholds): string {
  const auto = thresholdLabel(thresholds.auto_merge);
  const low = thresholdLabel(thresholds.review_low);
  switch (bandOf(probability, thresholds)) {
    case "join":
      return `${shown}: at or above your auto-merge threshold of ${auto}, so a match like this joins without asking.`;
    case "apart":
      return `${shown}: below your review threshold of ${low}, so a pair like this stays apart without asking.`;
    case "decide":
      if (thresholds.auto_merge - probability <= NEAR) {
        return `${shown}: just below your auto-merge threshold of ${auto}; that's why it's asking you.`;
      }
      if (probability - thresholds.review_low <= NEAR) {
        return `${shown}: just above your review threshold of ${low}; close enough to ask you rather than leave it apart.`;
      }
      return `${shown}: between your review threshold (${low}) and auto-merge (${auto}), so a person decides.`;
  }
}

/**
 * Where a probability sits on a scale running from `floor` to 1, as a
 * percentage of its width. The floor keeps the interesting part of the scale
 * wide: everything below it is "stays apart" anyway.
 */
export function scalePosition(probability: number, floor: number): number {
  const clamped = Math.min(Math.max(probability, floor), 1);
  return ((clamped - floor) / (1 - floor)) * 100;
}

/** The scale's left end: a round tenth below the review threshold, at most 0.5. */
export function scaleFloor(thresholds: Thresholds): number {
  return Math.min(0.5, Math.floor((thresholds.review_low - 0.1) * 10) / 10);
}
