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

/** The bands in scale order, left to right. */
export const BANDS: readonly Band[] = ["apart", "decide", "join"];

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

/** How many of a sample's pairs fall in each band. */
export type BandCounts = Record<Band, number>;

/** Count a sample of match probabilities band by band, under `thresholds`. */
export function bandCounts(probabilities: readonly number[], thresholds: Thresholds): BandCounts {
  const counts: BandCounts = { apart: 0, decide: 0, join: 0 };
  for (const probability of probabilities) counts[bandOf(probability, thresholds)] += 1;
  return counts;
}

/**
 * One band's count under the draft thresholds against the published ones, in
 * the studio's words (design §5.6: "≈340 more pairs would enter review"). The
 * `≈` is honest: the counts come from a sample of recently scored pairs, and the
 * next run scores its own.
 */
export function bandDelta(draft: number, published: number): string {
  const delta = draft - published;
  if (delta === 0) return "as published";
  return `≈${String(Math.abs(delta))} ${delta > 0 ? "more" : "fewer"} than published`;
}

/** What the pairs in each band do, for the publish confirmation: [one, many]. */
const BAND_OUTCOME: Record<Band, readonly [string, string]> = {
  apart: ["stays apart", "stay apart"],
  decide: ["comes to review", "come to review"],
  join: ["joins without asking", "join without asking"],
};

/**
 * The thresholds a publish changed, restated for its confirmation: "Review from
 * 0.60, unchanged; auto-merge at 0.95 → 0.97." Two decimals, the sliders' own
 * unit.
 */
export function thresholdChange(before: Thresholds, after: Thresholds): string {
  const part = (name: string, from: number, to: number) =>
    from === to
      ? `${name} ${to.toFixed(2)}, unchanged`
      : `${name} ${from.toFixed(2)} → ${to.toFixed(2)}`;
  return `${part("Review from", before.review_low, after.review_low)}; ${part("auto-merge at", before.auto_merge, after.auto_merge)}.`;
}

/**
 * The same change in pairs, from the sample: "Of the 43 recently scored pairs,
 * ≈12 more come to review and ≈12 fewer join without asking." `null` for an
 * empty sample, which has nothing to say.
 */
export function bandShift(sample: number, draft: BandCounts, published: BandCounts): string | null {
  if (sample === 0) return null;
  const parts = BANDS.filter((band) => draft[band] !== published[band]).map((band) => {
    const delta = draft[band] - published[band];
    const [one, many] = BAND_OUTCOME[band];
    return `≈${String(Math.abs(delta))} ${delta > 0 ? "more" : "fewer"} ${Math.abs(delta) === 1 ? one : many}`;
  });
  const of = `${String(sample)} recently scored pair${sample === 1 ? "" : "s"}`;
  const last = parts.pop();
  if (last === undefined) return `None of the ${of} changes band.`;
  return `Of the ${of}, ${parts.length > 0 ? `${parts.join(", ")} and ${last}` : last}.`;
}
