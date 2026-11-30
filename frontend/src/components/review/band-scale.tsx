"use client";

import {
  BAND_LABEL,
  bandSentence,
  scaleFloor,
  scalePosition,
  thresholdLabel,
} from "@/lib/domain/bands";
import type { Thresholds } from "@/lib/domain/config";

/**
 * Where this pair sits between the dataset's two thresholds, and why the engine
 * is asking (design §3.3, "explain, don't gate").
 *
 * Three bands, each said by its position on the scale and its label, with the
 * state colour repeating it (design §3.3):
 * - stays apart, below the review threshold (negative);
 * - you decide, the review queue itself (caution);
 * - joins, from auto-merge up (positive).
 *
 * The same three colours mark the same three bands on the threshold editor's
 * histogram, so a steward meets one vocabulary in both places.
 *
 * The pair's marker is placed by its raw probability, the value the engine
 * compares, and the sentence under it uses the confidence the rest of the
 * screen shows.
 *
 * Deliberately still. The inbox is worked by keyboard, a pair at a time, and
 * j/k/m/n/x must stay instant (motion.md's frequency gate); a scale that slid
 * its marker on every key would be the opposite.
 */
export function BandScale({
  probability,
  shown,
  thresholds,
}: {
  /** The pair's raw match probability. */
  probability: number;
  /** The pair's displayed confidence, e.g. "93%". */
  shown: string;
  thresholds: Thresholds;
}) {
  const floor = scaleFloor(thresholds);
  const low = scalePosition(thresholds.review_low, floor);
  const auto = scalePosition(thresholds.auto_merge, floor);
  const at = scalePosition(probability, floor);
  return (
    <figure className="flex flex-col gap-1" data-testid="band-scale">
      <div className="relative h-7" aria-hidden="true">
        <div className="absolute inset-x-0 top-2.5 flex h-2 overflow-hidden rounded-full">
          <span className="bg-negative/45 h-full" style={{ width: `${String(low)}%` }} />
          {/* 70%: at full strength the light theme's caution is a dark amber that
              outweighs the two bands beside it. The label carries the colour. */}
          <span className="bg-caution/70 h-full" style={{ width: `${String(auto - low)}%` }} />
          <span className="bg-positive h-full flex-1" />
        </div>
        <span
          className="bg-foreground ring-card absolute top-0 h-7 w-1 -translate-x-1/2 rounded-full ring-2"
          style={{ left: `${String(at)}%` }}
          data-testid="band-marker"
        />
      </div>
      <div className="text-muted-foreground relative h-4 text-[11px]" aria-hidden="true">
        <span className="text-negative absolute left-0 whitespace-nowrap">{BAND_LABEL.apart}</span>
        <span
          className="text-caution absolute -translate-x-1/2 whitespace-nowrap"
          style={{ left: `${String((low + auto) / 2)}%` }}
        >
          {BAND_LABEL.decide}
        </span>
        <span className="text-positive absolute right-0 whitespace-nowrap">{BAND_LABEL.join}</span>
      </div>
      <figcaption className="text-muted-foreground text-xs" data-testid="band-sentence">
        <span className="sr-only">
          {`Below ${thresholdLabel(thresholds.review_low)} a pair stays apart; from ${thresholdLabel(thresholds.review_low)} to ${thresholdLabel(thresholds.auto_merge)} you decide; from ${thresholdLabel(thresholds.auto_merge)} it joins. `}
        </span>
        {bandSentence(probability, shown, thresholds)}
      </figcaption>
    </figure>
  );
}
