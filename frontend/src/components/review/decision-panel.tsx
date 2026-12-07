"use client";

import { Check, GitMerge, SkipForward, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { displayName } from "@/lib/domain/attributes";
import { useActiveThresholds, useOrgEntityType } from "@/lib/query/config";
import { useRecordPair, type Resolution, type ReviewRow } from "@/lib/query/reviews";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { BandScale } from "./band-scale";
import { FieldCompareGrid } from "./field-compare-grid";
import { WaterfallChart } from "./waterfall-chart";

export function probabilityLabel(probability: number | null): string {
  if (probability === null) return "no score";
  return `${(probability * 100).toFixed(1)}%`;
}

/** A score the server already projected to the 1–100 scale: render it
 * verbatim. Probability-domain labels (band bounds, thresholds) keep
 * `probabilityLabel`; a per-record score is never re-projected client-side,
 * so every surface shows the one projection's integer. */
export function confidenceLabel(confidence: number | null | undefined): string {
  if (confidence === null || confidence === undefined) return "no score";
  return `${confidence.toString()}%`;
}

export const REASON_COPY: Record<string, string> = {
  gray_band: "scored between your review threshold and auto-merge — the engine is asking you",
  never_unsatisfiable: "a never-assertion cannot be honored without your help",
  coherence: "the entity looks internally inconsistent",
};

interface DecisionPanelProps {
  org: string;
  review: ReviewRow;
  disabled: boolean;
  onResolve: (resolution: Resolution) => void;
  showKeyHints: boolean;
  /** Steward-only: opens the editable merge dialog (spec 2.8). Absent for
   * viewers and for entity-subject reviews, which have no pair to merge. */
  onOpenMerge?: (() => void) | undefined;
  /** The AI recommendation slot (V6). Optional so the panel renders without it —
   * AI-off is a clean absence here, not a hole. */
  recommendation?: React.ReactNode;
}

/** The right-hand decision panel (design §5.3): the pair, why it's here, the
 * two records field by field, and the evidence waterfall — with the three
 * verdicts. The grid answers "are these the same person?"; the waterfall
 * answers "why does the engine think so?". A steward needs both. */
export function DecisionPanel({
  org,
  review,
  disabled,
  onResolve,
  showKeyHints,
  onOpenMerge,
  recommendation,
}: DecisionPanelProps) {
  const ds = useDatasetSlug();
  const thresholds = useActiveThresholds(org, ds);
  // Who the two records are, before which rows they are. This is the read the
  // compare grid below already makes (one cache entry, prefetched for the
  // cursor's neighbours), so the names cost no request of their own. They are
  // plain text that is either there or not: no skeleton and no entrance, since
  // this panel changes on every j and k.
  const entityType = useOrgEntityType(org, ds);
  const pair = useRecordPair(org, ds, review.rec_a_key, review.rec_b_key);
  const nameOf = (key: string | null): string => {
    const record = pair.data?.items.find((item) => item.record_key === key);
    return record ? displayName(record.attributes, entityType) : "";
  };
  const nameA = nameOf(review.rec_a_key);
  const nameB = nameOf(review.rec_b_key);
  return (
    <Card className="flex h-full flex-col" data-testid="decision-panel" data-tour="review-decision">
      <CardHeader className="p-4 pb-2 lg:p-6 lg:pb-2">
        {(nameA !== "" || nameB !== "") && (
          <p className="text-lg font-medium tracking-tight" data-testid="pair-names">
            {nameA || "Unnamed record"}
            <span className="text-muted-foreground font-normal"> and </span>
            {nameB || "Unnamed record"}
          </p>
        )}
        <CardTitle className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-base">
          <span className="font-mono text-sm">{review.rec_a_key ?? "?"}</span>
          <span className="text-muted-foreground text-xs">vs</span>
          <span className="font-mono text-sm">{review.rec_b_key ?? "?"}</span>
          <span
            className="bg-secondary text-secondary-foreground ml-auto rounded-full px-2 py-0.5 font-sans text-xs"
            data-testid="review-probability"
          >
            {confidenceLabel(review.confidence)}
          </span>
        </CardTitle>
        <p className="text-muted-foreground text-xs">
          {REASON_COPY[review.reason] ?? review.reason}
        </p>
        {review.match_probability !== null && (
          // Its height is held while the thresholds load, so the evidence
          // below does not jump when the scale arrives.
          <div className="min-h-[4.5rem] pt-2">
            {thresholds && (
              <BandScale
                probability={review.match_probability}
                shown={confidenceLabel(review.confidence)}
                thresholds={thresholds}
              />
            )}
          </div>
        )}
      </CardHeader>
      <CardContent className="flex min-h-0 flex-1 flex-col gap-4 p-4 pt-2 lg:p-6 lg:pt-2">
        <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto">
          <FieldCompareGrid org={org} keyA={review.rec_a_key} keyB={review.rec_b_key} />
          <WaterfallChart blob={review.waterfall} />
        </div>
        {/* Above the buttons and below the evidence, which is the order a
            steward reads in: the grid and waterfall are what they judge from,
            the suggestion is a second opinion on it, and the verdict is
            theirs. Putting it at the top would have it read as the answer. */}
        {recommendation}
        {onOpenMerge !== undefined && (
          <Button
            variant="secondary"
            className="w-full"
            disabled={disabled}
            onClick={onOpenMerge}
            data-testid="open-merge-dialog"
          >
            <GitMerge />
            Edit &amp; merge the group…
          </Button>
        )}
        <div className="grid grid-cols-3 gap-2">
          <Button
            variant="default"
            disabled={disabled}
            onClick={() => {
              onResolve("match");
            }}
            data-testid="resolve-match"
          >
            <Check />
            Match
            {showKeyHints && (
              <kbd className="bg-primary-foreground/20 ml-1 rounded px-1 text-[10px]">m</kbd>
            )}
          </Button>
          <Button
            variant="outline"
            disabled={disabled}
            onClick={() => {
              onResolve("no_match");
            }}
            data-testid="resolve-no-match"
          >
            <X />
            Not a match
            {showKeyHints && <kbd className="bg-muted ml-1 rounded px-1 text-[10px]">n</kbd>}
          </Button>
          <Button
            variant="ghost"
            disabled={disabled}
            onClick={() => {
              onResolve("dismiss");
            }}
            data-testid="resolve-dismiss"
          >
            <SkipForward />
            Dismiss{showKeyHints && <kbd className="bg-muted ml-1 rounded px-1 text-[10px]">x</kbd>}
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}
