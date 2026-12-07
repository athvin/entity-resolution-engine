"use client";

import { useState } from "react";
import { Calculator } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { BffRequestError } from "@/lib/api/client";
import type { Thresholds } from "@/lib/domain/config";
import { pairsAtLeast, storedPairs, type ScoreBucket } from "@/lib/domain/distributions";
import { useBlockingEstimate } from "@/lib/query/blocking";
import { oneIn } from "@/components/runs/run-cost";

function count(value: number): string {
  return value.toLocaleString("en-US");
}

/** `part` as a share of `whole`, to one decimal, or null when there is no whole. */
function share(part: number, whole: number): string | null {
  if (whole <= 0) return null;
  const pct = (part / whole) * 100;
  return `${pct < 0.1 && part > 0 ? "<0.1" : pct.toFixed(1)}%`;
}

interface Step {
  id: string;
  label: string;
  pairs: number;
  /** How this step relates to the one above it. */
  ratio: string | null;
}

/**
 * Where the blocking rules are decided, what they cost (#1523): every possible
 * pair, the pairs the rules compare, the pairs kept with their evidence, and
 * the pairs that join without asking. A funnel, read top to bottom.
 *
 * The four counts span orders of magnitude, so each step is said as a ratio of
 * the one above rather than drawn as bars against the first, which would leave
 * every bar but one invisible (`oneIn`'s reasoning on the Runs page).
 *
 * On demand, like the Runs page's estimate: counting candidate pairs opens the
 * lake. And honest about what it measures: the estimate counts with the rules
 * of the model the next run will use, which are the PUBLISHED ones, so an
 * edit in this card shows here once it is published. The last two steps are
 * the pairs the lake holds today.
 */
export function BlockingFunnel({
  org,
  ds,
  histogram,
  thresholds,
}: {
  org: string;
  ds: string;
  histogram: readonly ScoreBucket[] | undefined;
  /** The published thresholds: the ones today's stored pairs were cut by. */
  thresholds: Thresholds | null;
}) {
  const [asked, setAsked] = useState(false);
  const estimate = useBlockingEstimate(org, ds, asked);
  const unavailable =
    estimate.error instanceof BffRequestError && estimate.error.status === 409
      ? estimate.error.message
      : null;

  if (!asked) {
    return (
      <div className="flex flex-wrap items-center gap-3" data-testid="blocking-funnel">
        <Button
          variant="outline"
          size="sm"
          data-testid="blocking-funnel-estimate"
          onClick={() => {
            setAsked(true);
          }}
        >
          <Calculator /> What these rules cost
        </Button>
        <p className="text-muted-foreground text-xs">
          Counts the pairs your published rules compare, against every pair there could be.
        </p>
      </div>
    );
  }
  if (estimate.isPending) return <Skeleton className="h-28 w-full" />;
  if (unavailable !== null) {
    return (
      <p className="text-muted-foreground text-sm" data-testid="blocking-funnel-unavailable">
        {unavailable}
      </p>
    );
  }
  if (estimate.isError) {
    return (
      <p className="text-negative text-sm" role="alert" data-testid="blocking-funnel-error">
        The estimate could not be computed.
      </p>
    );
  }

  const { total_possible_pairs: possible, candidate_pairs: compared, per_rule } = estimate.data;
  const steps: Step[] = [
    { id: "possible", label: "Every possible pair", pairs: possible, ratio: null },
    {
      id: "compared",
      label: "Compared by your blocking rules",
      pairs: compared,
      ratio: oneIn(compared, possible),
    },
  ];
  if (histogram) {
    const kept = storedPairs(histogram);
    steps.push({
      id: "kept",
      label: "Kept, scoring at or above review",
      pairs: kept,
      ratio: share(kept, compared),
    });
    if (thresholds) {
      const joined = pairsAtLeast(histogram, thresholds.auto_merge);
      steps.push({
        id: "joined",
        label: `Joined without asking, at ${thresholds.auto_merge.toFixed(2)} or above`,
        pairs: joined,
        ratio: share(joined, kept),
      });
    }
  }

  return (
    <div className="flex flex-col gap-3" data-testid="blocking-funnel">
      <ol className="flex flex-col">
        {steps.map((step, index) => (
          <li
            key={step.id}
            className="grid grid-cols-[1fr_auto] items-baseline gap-x-3 border-b py-2 last:border-0"
            data-testid={`blocking-funnel-${step.id}`}
          >
            <span className="text-sm">
              {/* The indent is the funnel: each step is a cut of the one above. */}
              <span className="text-muted-foreground mr-2 tabular-nums" aria-hidden="true">
                {"›".repeat(index)}
              </span>
              {step.label}
            </span>
            <span className="text-right">
              <span className="font-medium tabular-nums">{count(step.pairs)}</span>
              {step.ratio && (
                <span className="text-muted-foreground block text-xs tabular-nums">
                  {step.id === "compared" ? step.ratio : `${step.ratio} of the step above`}
                </span>
              )}
            </span>
          </li>
        ))}
      </ol>
      {per_rule.length > 1 && (
        <ul className="flex flex-col gap-1" data-testid="blocking-funnel-rules">
          {per_rule.map((rule) => (
            <li key={rule.match_key} className="flex items-baseline justify-between gap-3 text-xs">
              <span className="min-w-0 truncate font-mono" title={rule.blocking_rule}>
                {rule.blocking_rule}
              </span>
              <span className="text-muted-foreground shrink-0 tabular-nums">
                adds {count(rule.marginal_pairs)}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p className="text-muted-foreground text-xs">
        Compared with the rules of the model your next run will use, which are the published ones:
        an edit above counts here once it is published. The last two steps are the pairs the lake
        holds today.
      </p>
    </div>
  );
}
