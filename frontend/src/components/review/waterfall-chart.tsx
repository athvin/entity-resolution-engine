"use client";

import { describeRow, parseEvidence } from "@/lib/domain/evidence";
import { cn } from "@/lib/utils";

/**
 * The evidence waterfall (design §5.3): every comparison's log2 match weight as
 * a horizontal bar from a centre axis — right supports the match, left argues
 * against. Deliberately hand-rolled DOM/CSS (no canvas): pixel-deterministic
 * for visual baselines and legible to assistive tech.
 *
 * Polarity is carried three times: the bar's side of the axis, the sign on the
 * number, and the state colour (positive for, negative against). The colour is
 * the redundant one (design §3.3).
 *
 * From `sm` the label has its own column. It used to overlay the bar's left
 * half, which is exactly where a bar that argues against is drawn, so the
 * words "argues against" sat underneath their own bar.
 */
export function WaterfallChart({
  blob,
  reveal = false,
}: {
  blob: Record<string, unknown> | null | undefined;
  /**
   * Grow the bars from the axis as the chart opens (#1352), staggered, each
   * away from the centre in its own direction. Only where evidence opens on a
   * click: the score-band browser and the match preview. Never in the triage
   * loop, where a pair changes on every key (motion.md's frequency gate).
   * The bars carry no text, so a bar scaling distorts nothing.
   */
  reveal?: boolean;
}) {
  const evidence = parseEvidence(blob);
  if (evidence.rows.length === 0) {
    return <p className="text-muted-foreground text-sm">No evidence recorded for this pair.</p>;
  }
  const maxMagnitude = Math.max(...evidence.rows.map((row) => Math.abs(row.weight)), 0.1);

  return (
    <div className="flex flex-col gap-1.5" data-testid="waterfall-chart">
      {evidence.rows.map((row, index) => {
        const share = Math.abs(row.weight) / maxMagnitude;
        return (
          <div
            key={row.column}
            className="grid grid-cols-[1fr_auto] items-end gap-x-3 text-sm sm:grid-cols-[minmax(0,15rem)_1fr_auto] sm:items-center"
          >
            {/* Below sm the label sits above its bar; from sm it has its own column. */}
            <span className="text-muted-foreground col-span-2 text-xs sm:col-span-1">
              {describeRow(row)}
            </span>
            <div className="min-w-0">
              <div className="relative h-6">
                {/* centre axis */}
                <span className="bg-border absolute inset-y-0 left-1/2 w-px" />
                <span
                  className={cn(
                    "absolute inset-y-1 w-(--bar-w) rounded-sm",
                    row.supports
                      ? "bg-positive left-1/2 origin-left"
                      : "bg-negative right-1/2 origin-right",
                    reveal && "motion-safe:animate-bar-grow",
                  )}
                  style={
                    {
                      "--bar-w": `${String(Math.max(share * 50, 1.5))}%`,
                      animationDelay: reveal ? `${String(index * 60)}ms` : undefined,
                    } as React.CSSProperties
                  }
                  data-testid={`waterfall-bar-${row.column}`}
                />
              </div>
            </div>
            <span
              className={cn(
                "w-12 text-right font-mono text-xs tabular-nums",
                // The sign and the bar's side carry the polarity; the colour repeats it.
                row.weight > 0 && "text-positive",
                row.weight < 0 && "text-negative",
                row.weight === 0 && "text-muted-foreground",
              )}
            >
              {row.weight >= 0 ? "+" : ""}
              {row.weight.toFixed(1)}
            </span>
          </div>
        );
      })}
      {evidence.totalWeight !== null && (
        <div className="text-muted-foreground mt-1 border-t pt-1.5 text-right text-xs">
          total match weight{" "}
          <span className="text-foreground font-mono font-medium">
            {evidence.totalWeight >= 0 ? "+" : ""}
            {evidence.totalWeight.toFixed(1)}
          </span>
        </div>
      )}
    </div>
  );
}
