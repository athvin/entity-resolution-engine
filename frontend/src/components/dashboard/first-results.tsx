"use client";

import Link from "next/link";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { firstResultsFigures } from "@/lib/domain/first-results";
import type { Metrics } from "@/lib/query/hooks";
import { cn } from "@/lib/utils";

/**
 * The onboarding checklist's last state (#1350): what the first resolution
 * made of the delivered records, in the order it happened, and the two places
 * to go next.
 *
 * The app's one flourish (motion.md, "The first results"). When the first run
 * is seen to succeed, the bars grow from the axis one after another. The
 * figures are at full value from the first frame: they are the content, the
 * bars only draw them, and nothing counts up. Arriving after the run finished
 * shows the same card, still.
 */
export function FirstResultsCard({
  org,
  ds,
  metrics,
  watched,
}: {
  org: string;
  ds: string;
  metrics: Metrics;
  /** Whether this visit saw the first results arrive. */
  watched: boolean;
}) {
  const figures = firstResultsFigures(metrics);
  const closeCalls = metrics.open_reviews;
  return (
    <Card data-testid="first-results" data-watched={watched ? "true" : "false"}>
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-base">Your first golden records are in.</CardTitle>
        <p className="text-muted-foreground text-sm">
          What the first full run made of the records you delivered.
        </p>
      </CardHeader>
      <CardContent className="flex flex-col gap-5 p-4 pt-2 lg:p-6 lg:pt-2">
        <dl className="flex flex-col gap-3">
          {figures.map((figure, index) => (
            <div
              key={figure.key}
              className="flex flex-col gap-1 sm:grid sm:grid-cols-[11rem_minmax(0,1fr)] sm:items-center sm:gap-4"
              data-testid={`first-results-${figure.key}`}
            >
              <dt className="text-muted-foreground text-sm">{figure.label}</dt>
              <dd className="flex items-center gap-3">
                {/* The figure's share of the records that went in. Decoration:
                    the number beside it says everything the bar does. */}
                <span aria-hidden="true" className="bg-muted h-2 min-w-0 flex-1 rounded-full">
                  <span
                    className={cn(
                      "block h-full origin-left rounded-full",
                      // The result, golden records out, carries the weight.
                      figure.key === "golden" ? "bg-foreground" : "bg-foreground/40",
                      watched && "motion-safe:animate-bar-grow",
                    )}
                    style={{
                      width: `${String(figure.share * 100)}%`,
                      animationDelay: watched ? `${String(index * 90)}ms` : undefined,
                    }}
                  />
                </span>
                <span className="w-20 shrink-0 text-right text-sm font-medium tabular-nums">
                  {figure.value.toLocaleString()}
                </span>
              </dd>
            </div>
          ))}
        </dl>
        <div className="flex flex-wrap gap-2">
          {closeCalls > 0 && (
            <Button asChild>
              <Link href={`/${org}/${ds}/reviews`} data-testid="first-results-review">
                Review the {closeCalls.toLocaleString()} close call{closeCalls === 1 ? "" : "s"}
              </Link>
            </Button>
          )}
          <Button asChild variant="outline">
            <Link href={`/${org}/${ds}/records`} data-testid="first-results-browse">
              Browse golden records
            </Link>
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}
