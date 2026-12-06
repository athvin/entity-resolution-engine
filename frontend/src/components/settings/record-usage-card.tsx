"use client";

import type { CSSProperties } from "react";
import { AlertTriangle, CircleSlash } from "lucide-react";

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import {
  allowanceStanding,
  onFreePlan,
  useRecordUsage,
  type AllowanceStanding,
  type RecordUsage,
} from "@/lib/query/record-usage";
import { cn } from "@/lib/utils";

/** There is no billing yet, so upgrading is a conversation with sales. */
const UPGRADE_ADDRESS = PRICING_CONFIG.SALES_URL.replace(/^mailto:/, "");

function count(value: number): string {
  return value.toLocaleString("en-US");
}

/** What the standing means, in a sentence, with the figures it rests on. */
export function standingSentence(usage: RecordUsage, standing: AllowanceStanding): string {
  // The free plan has no buffer, so it is never "over": within, or refusing.
  if (onFreePlan(usage)) {
    return standing === "refusing"
      ? `All ${count(usage.allowance ?? 0)} records on the free plan are used. New records are refused; reads, reviews and exports carry on.`
      : `${count(usage.remaining ?? 0)} records left on the free plan.`;
  }
  switch (standing) {
    case "unlimited":
      return "No record allowance is set for this organization, so new records are never refused.";
    case "within":
      return `${count(usage.remaining ?? 0)} records left in your allowance.`;
    case "over":
      return `Over your allowance by ${count(usage.records - (usage.allowance ?? 0))} records. New records are still accepted up to ${count(usage.limit ?? 0)}, then refused until the allowance is raised.`;
    case "refusing":
      return `Your allowance and the buffer above it are used. New records are refused until the allowance is raised; reads, reviews and exports carry on.`;
  }
}

/**
 * Connected records against the org's record allowance (#1522).
 *
 * The bar is the allowance; the region past its end is the soft buffer the
 * pricing page promises (10%), drawn to scale in the same track so "over the
 * allowance, not refused yet" is visible rather than explained. The free
 * plan has no buffer (#1619): its track ends at the allowance, and the card
 * names the plan and how to upgrade. State colour rides on a glyph and a
 * sentence, never alone (frontend-design-system §3.3).
 */
export function RecordUsageCard({ org }: { org: string }) {
  const usage = useRecordUsage(org);
  return (
    <Card data-testid="record-usage">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-base">Records</CardTitle>
        <CardDescription>
          Connected records across every dataset: each person or company record a system has sent,
          counted once however often it is re-delivered.
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-4 p-4 pt-2 text-sm lg:p-6 lg:pt-3">
        {usage.isPending ? (
          <Skeleton className="h-16 w-full" />
        ) : usage.isError ? (
          <p className="text-muted-foreground" data-testid="record-usage-error">
            The record count could not be read just now.
          </p>
        ) : (
          <RecordUsageBody usage={usage.data} />
        )}
      </CardContent>
    </Card>
  );
}

export function RecordUsageBody({ usage }: { usage: RecordUsage }) {
  const standing = allowanceStanding(usage);
  const free = onFreePlan(usage);
  // The track spans the refusal limit; the allowance sits at its share of it.
  const span = usage.limit ?? usage.allowance ?? usage.records;
  const share = (n: number) => (span > 0 ? Math.min(100, (n / span) * 100) : 0);
  return (
    <>
      <p className="flex flex-wrap items-baseline gap-x-2" data-testid="record-usage-total">
        <span className="text-2xl font-semibold tabular-nums">{count(usage.records)}</span>
        <span className="text-muted-foreground">
          {usage.allowance === null ? "records" : `of ${count(usage.allowance)} allowed`}
        </span>
      </p>
      {free && (
        <p className="font-medium" data-testid="record-usage-plan">
          Free plan — {count(usage.allowance ?? 0)} records
        </p>
      )}
      {usage.allowance !== null && (
        <div aria-hidden="true" className="flex flex-col gap-1">
          <span className="bg-muted relative block h-2 rounded-full">
            <span
              className={cn(
                "absolute inset-y-0 left-0 w-(--bar-w) rounded-full",
                standing === "refusing"
                  ? "bg-negative"
                  : standing === "over"
                    ? "bg-caution"
                    : "bg-foreground/70",
              )}
              style={{ "--bar-w": `${String(share(usage.records))}%` } as CSSProperties}
              data-testid="record-usage-bar"
            />
            <span
              className="bg-foreground absolute inset-y-[-3px] w-px"
              style={{ left: `${String(share(usage.allowance))}%` }}
            />
          </span>
          <span className="text-muted-foreground flex justify-between text-xs tabular-nums">
            <span>0</span>
            <span>
              {free
                ? `limit ${count(usage.allowance)}`
                : `allowance ${count(usage.allowance)} · buffer to ${count(usage.limit ?? 0)}`}
            </span>
          </span>
        </div>
      )}
      <p
        className="flex items-start gap-2"
        role={standing === "over" || standing === "refusing" ? "status" : undefined}
        data-testid="record-usage-standing"
        data-standing={standing}
      >
        {standing === "refusing" ? (
          <CircleSlash className="text-negative mt-0.5 size-4 shrink-0" aria-hidden="true" />
        ) : standing === "over" ? (
          <AlertTriangle className="text-caution mt-0.5 size-4 shrink-0" aria-hidden="true" />
        ) : null}
        <span>{standingSentence(usage, standing)}</span>
      </p>
      {free && (
        <p className="text-muted-foreground" data-testid="record-usage-upgrade">
          Need more than {count(usage.allowance ?? 0)} records? Contact{" "}
          <a
            href={PRICING_CONFIG.SALES_URL}
            className="text-brand-ink font-medium underline-offset-4 hover:underline"
          >
            {UPGRADE_ADDRESS}
          </a>{" "}
          to upgrade.
        </p>
      )}
      {usage.datasets.length > 1 && (
        <ul className="text-muted-foreground flex flex-col gap-0.5 text-xs tabular-nums">
          {usage.datasets.map((dataset) => (
            <li key={dataset.name} className="flex justify-between gap-4">
              <span>
                <span className="font-mono">{dataset.name}</span>
                {dataset.sample ? " · sample" : ""}
              </span>
              <span>{count(dataset.records)}</span>
            </li>
          ))}
        </ul>
      )}
      {(usage.exempt ?? 0) > 0 && (
        <p className="text-muted-foreground text-xs" data-testid="record-usage-exempt">
          {count(usage.exempt ?? 0)} records from the tour&apos;s sample don&apos;t count toward
          this total.
        </p>
      )}
    </>
  );
}
