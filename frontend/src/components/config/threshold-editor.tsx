"use client";

import { useMemo } from "react";

import { BAND_LABEL, BANDS, bandDelta } from "@/lib/domain/bands";
import type { Thresholds } from "@/lib/domain/config";
import {
  histogramBands,
  rebucket,
  storedPairs,
  type ScoreBucket,
} from "@/lib/domain/distributions";
import { cn } from "@/lib/utils";

/** Each band's colour, the same three the review scale uses (band-scale.tsx). */
const BAND_TEXT: Record<(typeof BANDS)[number], string> = {
  apart: "text-negative",
  decide: "text-caution",
  join: "text-positive",
};

const BUCKETS = 25; // 0.50 … 1.00 in 0.02 steps

interface ThresholdEditorProps {
  /**
   * Every stored pair's score in hundredth-wide buckets (`…/distributions`,
   * #1523). A threshold moves in hundredths, so each band's count is exact.
   */
  histogram: readonly ScoreBucket[];
  value: Thresholds;
  /**
   * The thresholds in force: the active config's. Drawn dashed under the
   * draft's lines, and the base every band's count is compared with. `null`
   * when the active config publishes none.
   */
  published: Thresholds | null;
  onChange: (next: Thresholds) => void;
  disabled: boolean;
  /**
   * Whether `histogram` is still being fetched.
   *
   * Without it an empty array is indistinguishable from "no pairs have been
   * scored", and the counts below would state that as a fact: "0 pairs" in
   * every band, a confident answer given before the question could be
   * answered. Same bug as the version-history card one panel down, and the
   * same fix.
   */
  pending?: boolean;
}

/**
 * The two thresholds over the histogram of every stored pair (design §5.6;
 * the whole corpus since #1523, where it was a 200-pair sample).
 * The gray band between them is shaded: that band IS the review queue.
 *
 * What a change costs is said while it is being made (design §5.6: "≈340 more
 * pairs would enter review"). The published thresholds stay on the chart as
 * dashed lines, and each band counts its pairs against them. Everything
 * follows the thumb with no motion: the counts are a few hundred comparisons
 * per render, and a slider whose consequences lag behind it is the opposite
 * of direct manipulation (motion.md, "Deliberately not animated").
 *
 * Hand-rolled SVG: deterministic pixels, no canvas. It stretches to the card's
 * width (`preserveAspectRatio="none"`), so its strokes do not scale with it
 * and its axis labels are HTML.
 */
export function ThresholdEditor({
  histogram,
  value,
  published,
  onChange,
  disabled,
  pending = false,
}: ThresholdEditorProps) {
  const buckets = useMemo(() => rebucket(histogram, 0.5, BUCKETS), [histogram]);
  const max = Math.max(...buckets, 1);
  const total = storedPairs(histogram);
  const counts = histogramBands(histogram, value);
  const baseline = published ? histogramBands(histogram, published) : null;

  const x = (p: number) => ((p - 0.5) / 0.5) * 100;

  return (
    <div className="flex flex-col gap-3" data-testid="threshold-editor">
      <div className="flex flex-col gap-1">
        <svg
          viewBox="0 0 100 28"
          preserveAspectRatio="none"
          className="h-24 w-full"
          role="img"
          aria-label="Score histogram"
        >
          {/* gray band shading between review_low and auto_merge */}
          <rect
            x={x(Math.max(value.review_low, 0.5))}
            y={0}
            width={Math.max(x(value.auto_merge) - x(Math.max(value.review_low, 0.5)), 0)}
            height={28}
            className="fill-caution/10"
            data-testid="gray-band"
          />
          {buckets.map((count, index) => {
            const p = 0.5 + (index / BUCKETS) * 0.5;
            const height = (count / max) * 26;
            const above = p >= value.auto_merge;
            const inGray = p >= value.review_low && p < value.auto_merge;
            return (
              <rect
                key={index}
                x={(index / BUCKETS) * 100 + 0.4}
                y={28 - height}
                width={100 / BUCKETS - 0.8}
                height={height}
                className={cn(
                  // The review scale's three bands in its three colours
                  // (band-scale.tsx): stays apart, you decide, joins. Position
                  // on the axis says the band; the colour repeats it.
                  !above && !inGray && "fill-negative/45",
                  inGray && "fill-caution/70",
                  above && "fill-positive",
                )}
              />
            );
          })}
          {published && (
            // Where a moved threshold is published now, dashed, so the gap
            // between it and the draft's solid line is the change being made.
            // Drawn only once a threshold has moved: under an untouched line
            // the dashes would show through and make it look broken.
            <g data-testid="published-thresholds">
              {(["review_low", "auto_merge"] as const)
                .filter((key) => published[key] !== value[key])
                .map((key) => (
                  <line
                    key={key}
                    x1={x(published[key])}
                    x2={x(published[key])}
                    y1={0}
                    y2={28}
                    className="stroke-foreground/50"
                    strokeWidth={1}
                    strokeDasharray="3 3"
                    vectorEffect="non-scaling-stroke"
                    data-testid={`published-${key}`}
                  />
                ))}
            </g>
          )}
          <line
            x1={x(value.review_low)}
            x2={x(value.review_low)}
            y1={0}
            y2={28}
            className="stroke-caution"
            strokeWidth={1.5}
            vectorEffect="non-scaling-stroke"
          />
          <line
            x1={x(value.auto_merge)}
            x2={x(value.auto_merge)}
            y1={0}
            y2={28}
            className="stroke-positive"
            strokeWidth={1.5}
            vectorEffect="non-scaling-stroke"
          />
        </svg>
        <div
          className="text-muted-foreground flex justify-between font-mono text-[11px]"
          aria-hidden="true"
        >
          <span>0.50</span>
          <span>0.75</span>
          <span>1.00</span>
        </div>
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        <label className="flex flex-col gap-1 text-sm">
          <span className="flex items-baseline justify-between">
            <span>
              Review from <span className="font-mono">{value.review_low.toFixed(2)}</span>
            </span>
            <span className="text-muted-foreground text-xs">below: stays apart</span>
          </span>
          <input
            type="range"
            min={0.5}
            max={value.auto_merge - 0.01}
            step={0.01}
            value={value.review_low}
            disabled={disabled}
            data-testid="slider-review-low"
            onChange={(event) => {
              onChange({ ...value, review_low: Number(event.target.value) });
            }}
            className="accent-caution"
          />
        </label>
        <label className="flex flex-col gap-1 text-sm">
          <span className="flex items-baseline justify-between">
            <span>
              Auto-merge at <span className="font-mono">{value.auto_merge.toFixed(2)}</span>
            </span>
            <span className="text-muted-foreground text-xs">above: joins without asking</span>
          </span>
          <input
            type="range"
            min={value.review_low + 0.01}
            max={0.99}
            step={0.01}
            value={value.auto_merge}
            disabled={disabled}
            data-testid="slider-auto-merge"
            onChange={(event) => {
              onChange({ ...value, auto_merge: Number(event.target.value) });
            }}
            className="accent-positive"
          />
        </label>
      </div>

      {/* Each band's pairs under the draft, against the published thresholds.
          The delta line keeps two lines' height on a phone, where "≈12 fewer
          than published" wraps, so a count changing never moves the card. */}
      <dl className="grid grid-cols-3 gap-3 border-t pt-3" data-testid="band-counts">
        {BANDS.map((band) => (
          <div
            key={band}
            className="flex min-w-0 flex-col gap-0.5"
            data-testid={`band-count-${band}`}
          >
            <dt className={cn("text-[11px]", BAND_TEXT[band])}>{BAND_LABEL[band]}</dt>
            <dd className="text-sm font-medium tabular-nums">
              {pending ? "—" : `${String(counts[band])} pair${counts[band] === 1 ? "" : "s"}`}
            </dd>
            <dd className="text-muted-foreground min-h-8 text-xs sm:min-h-4">
              {pending || baseline === null ? "" : bandDelta(counts[band], baseline[band])}
            </dd>
          </div>
        ))}
      </dl>
      <p className="text-muted-foreground text-xs" data-testid="band-estimate">
        {pending
          ? // Deliberately does NOT contain "stored pairs": the visual spec
            // waits on that phrase, so keeping it out of the loading copy turns
            // an existing wait into a real readiness check for this panel
            // instead of one that matches both states.
            "Reading the score histogram…"
          : total === 0
            ? "No stored pairs yet — the counts fill in after the first run."
            : `Counted from all ${total.toLocaleString("en-US")} stored pairs. A pair scored below the review threshold is not kept, so there is nothing to count under it.${published ? " A moved threshold leaves a dashed line where it is published." : ""}`}
      </p>
    </div>
  );
}
