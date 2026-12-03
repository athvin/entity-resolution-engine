"use client";

import { useState, type ReactNode } from "react";
import Link from "next/link";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { describeEntityEvent } from "@/lib/domain/entity-events";
import type { EntityChangeCount } from "@/lib/domain/task-facts";
import { useRunEvents } from "@/lib/query/run-events";
import { cn } from "@/lib/utils";

/** The filter's words for each kind, in the order a reader meets them. */
const KINDS: { kind: string; label: string }[] = [
  { kind: "created", label: "New" },
  { kind: "member_added", label: "Gained records" },
  { kind: "merged", label: "Merged" },
  { kind: "split", label: "Split" },
  { kind: "member_removed", label: "Lost records" },
  { kind: "retired", label: "Retired" },
];

/**
 * What one run changed, entity by entity: the events the reconciler wrote for
 * this run (`GET …/runs/{run_id}/entity-events`), each said in words by the
 * same sentences an entity's own history uses, and each linking to the entity
 * it changed.
 *
 * The run page's clustering station already says how many ("3 new · 1
 * merged", from `finish`'s counts); this is the list behind that line. The
 * kinds filter offers only the kinds the run reported, with their counts, so
 * a filter never leads to an empty page. A finished run's events do not
 * change, so the card renders still and pages on request.
 */
export function RunChanges({
  org,
  ds,
  runId,
  counts,
}: {
  org: string;
  ds: string;
  runId: string;
  /** `finish`'s counts by kind, when the ledger carries them. */
  counts: readonly EntityChangeCount[] | undefined;
}) {
  const [kind, setKind] = useState<string | null>(null);
  const events = useRunEvents(org, ds, runId, kind, true);
  const offered = KINDS.filter((entry) =>
    (counts ?? []).some((c) => c.kind === entry.kind && c.n > 0),
  );
  const total = (counts ?? []).reduce((sum, c) => sum + c.n, 0);
  const rows = events.data?.pages.flatMap((page) => page.items) ?? [];

  return (
    <Card data-testid="run-changes">
      <CardHeader className="flex flex-row flex-wrap items-center gap-x-3 gap-y-2 p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          What this run changed
        </CardTitle>
        {offered.length > 0 && (
          <div
            className="flex flex-wrap gap-1.5"
            role="group"
            aria-label="Show changes of one kind"
          >
            <FilterChip
              active={kind === null}
              onClick={() => {
                setKind(null);
              }}
              testId="run-changes-all"
            >
              All <span className="tabular-nums">{total.toLocaleString("en-US")}</span>
            </FilterChip>
            {offered.map((entry) => (
              <FilterChip
                key={entry.kind}
                active={kind === entry.kind}
                onClick={() => {
                  setKind(entry.kind);
                }}
                testId={`run-changes-${entry.kind}`}
              >
                {entry.label}{" "}
                <span className="tabular-nums">
                  {(counts ?? []).find((c) => c.kind === entry.kind)?.n.toLocaleString("en-US")}
                </span>
              </FilterChip>
            ))}
          </div>
        )}
      </CardHeader>
      <CardContent className="p-4 pt-2 lg:p-6 lg:pt-3">
        {events.isPending ? (
          <Skeleton className="h-20 w-full" />
        ) : events.isError ? (
          <p className="text-muted-foreground text-sm" data-testid="run-changes-error">
            This run&apos;s changes could not be read just now.
          </p>
        ) : rows.length === 0 ? (
          <p className="text-muted-foreground text-sm" data-testid="run-changes-empty">
            No entity changed in this run — every record stayed where it was.
          </p>
        ) : (
          <>
            <ol
              className="divide-border flex flex-col divide-y text-sm"
              data-testid="run-changes-list"
            >
              {rows.map((event) => (
                <li key={event.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 py-2">
                  <Link
                    href={`/${org}/${ds}/records/${encodeURIComponent(event.entity_id)}`}
                    className="text-brand-ink shrink-0 font-mono text-xs hover:underline"
                  >
                    {event.entity_id}
                  </Link>
                  <span className="min-w-0 flex-1">{describeEntityEvent(event)}</span>
                </li>
              ))}
            </ol>
            {events.hasNextPage && (
              <Button
                variant="outline"
                size="sm"
                className="mt-3"
                disabled={events.isFetchingNextPage}
                onClick={() => void events.fetchNextPage()}
                data-testid="run-changes-more"
              >
                Show more
              </Button>
            )}
          </>
        )}
      </CardContent>
    </Card>
  );
}

function FilterChip({
  active,
  onClick,
  testId,
  children,
}: {
  active: boolean;
  onClick: () => void;
  testId: string;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      data-testid={testId}
      className={cn(
        "focus-visible:ring-ring min-h-11 rounded-full border px-3 text-xs outline-none focus-visible:ring-2 lg:min-h-8",
        active
          ? "border-brand bg-brand-subtle text-brand-ink"
          : "text-muted-foreground hover:text-foreground",
      )}
    >
      {children}
    </button>
  );
}
