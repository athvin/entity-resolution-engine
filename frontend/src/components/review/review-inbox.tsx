"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, Inbox, Layers, SkipForward, Sparkles, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { ConfirmTyped } from "@/components/ui/confirm-typed";
import { Skeleton } from "@/components/ui/skeleton";
import {
  fetchReviewIdsMatching,
  SELECT_ALL_CAP,
  useBulkResolve,
  useResolveReview,
  useReviewInbox,
  useStagedCount,
  type Resolution,
  type ReviewRow,
  usePrefetchRecordPairs,
  useRecordNames,
} from "@/lib/query/reviews";
import { pairTitle } from "@/lib/domain/record-names";
import { useOrgEntityType } from "@/lib/query/config";
import { BffRequestError } from "@/lib/api/client";
import type { UiAction } from "@/lib/telemetry/actions";
import { type InteractionSource, recordAction } from "@/lib/telemetry/interaction";
import { ViewsBar } from "@/components/views/views-bar";
import { MAX_BULK } from "@/lib/domain/adjudicate-bulk";
import { useDeleteView, useSaveView, useSavedViews } from "@/lib/query/views";
import {
  useRecommendBulk,
  useRecommendReview,
  useReviewRecommendations,
} from "@/lib/query/adjudicate";
import { cn } from "@/lib/utils";
import { confidenceLabel, DecisionPanel } from "./decision-panel";
import { MergeGroupDialog } from "./merge-group-dialog";
import { RecommendationBadge } from "./recommendation-badge";
import { SwipeCard } from "./swipe-card";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { useQueryClient } from "@tanstack/react-query";
import { JobFollow } from "@/components/records/job-receipt";
import { useJob } from "@/lib/query/hooks";
import { queryKeys } from "@/lib/query/keys";
import { useSubmitJob } from "@/lib/query/steward";
import { useObservedChange, usePageVisible } from "@/lib/use-motion";

/**
 * A steward's verdict, as a declared telemetry action.
 *
 * Exhaustive over `Resolution` by its type, so adding a fourth verdict is a
 * compile error here rather than a silently unmeasured decision.
 */
const REVIEW_ACTIONS: Record<Resolution, UiAction> = {
  match: "review.decide.match",
  no_match: "review.decide.no_match",
  dismiss: "review.decide.dismiss",
};

/**
 * What a confidence band is hiding, said out loud.
 *
 * A `never_unsatisfiable` escalation carries no match probability — it is a
 * structural contradiction, not a scored pair — so it falls outside every
 * band, and it is the most urgent item in the queue. A filter that removes it
 * silently is how an unanswerable constraint goes unanswered for months.
 */
function UnscoredHidden({ hidden, active }: { hidden: number; active: boolean }) {
  if (!active || hidden === 0) return null;
  return (
    <p className="text-muted-foreground text-xs" data-testid="unscored-hidden">
      {hidden} escalation{hidden === 1 ? "" : "s"} {hidden === 1 ? "has" : "have"} no score and{" "}
      {hidden === 1 ? "is" : "are"} outside every band — clear the filter to see{" "}
      {hidden === 1 ? "it" : "them"}.
    </p>
  );
}

/**
 * The confidence bands the inbox offers.
 *
 * A steward with a long queue clears it fastest from the top: the
 * high-confidence tail is where the decisions are quickest and most of them are
 * merges. The queue is FIFO by review id and had no way to say so.
 *
 * Bounds are inclusive on both sides, which is how the server reads them; the
 * labels say so rather than leaving a reader to discover which end is open.
 */
const BANDS: { key: string; label: string; min: number | null; max: number | null }[] = [
  { key: "all", label: "any confidence", min: null, max: null },
  { key: "high", label: "0.90 and above", min: 0.9, max: null },
  { key: "mid", label: "0.75 to 0.90", min: 0.75, max: 0.9 },
  { key: "low", label: "0.75 and below", min: null, max: 0.75 },
];

const REASONS = ["gray_band", "never_unsatisfiable", "coherence"] as const;

/**
 * The staged steward queue, said truthfully (#1348).
 *
 * A review decision is a STAGED action: `resolve_review` records it and
 * returns. Only an `apply_corrections` job turns staged decisions into rules,
 * and only an `apply_now` write starts one. So a steward who works a queue by
 * keyboard leaves every verdict waiting until something else applies them.
 * This banner said "they apply when the current run finishes", which no run
 * does. It now says what is waiting and why, and offers the one action that
 * applies them. When the count is seen to reach zero, it says how many were
 * applied, once.
 */
function StagedBanner({ org, isSteward }: { org: string; isSteward: boolean }) {
  const ds = useDatasetSlug();
  const staged = useStagedCount(org, ds);
  const submit = useSubmitJob(org, ds);
  const [applyJob, setApplyJob] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  // The count seen reaching zero while watched: how many were applied.
  const count = staged.data;
  const visible = usePageVisible();
  const [previous, setPrevious] = useState(count);
  const [appliedCount, setAppliedCount] = useState<number | null>(null);
  if (count !== previous) {
    if (count === 0 && previous !== undefined && previous > 0 && visible) {
      setAppliedCount(previous);
      setApplyJob(null);
    } else if (count !== undefined && count > 0) {
      setAppliedCount(null);
    }
    setPrevious(count);
  }

  if (count === undefined) return null;
  if (count === 0) {
    if (appliedCount === null) return null;
    return (
      <p className="animate-rise-in text-sm" role="status" data-testid="staged-applied">
        {appliedCount} queued decision{appliedCount === 1 ? "" : "s"} applied.
      </p>
    );
  }
  const applying = applyJob !== null;
  return (
    <Card className="border-foreground/40" data-testid="staged-banner">
      <CardContent className="flex flex-col gap-2 p-3 text-sm">
        <span className="flex flex-wrap items-center gap-2">
          <Layers className="text-foreground size-4" />
          <span>
            {count} decision{count === 1 ? "" : "s"} waiting to be applied.{" "}
            <span className="text-muted-foreground">
              Decisions apply when an apply job runs. A merge, unmerge or bulk decision starts one
              {isSteward ? ", or apply them now" : ""}.
            </span>
          </span>
          <span className="flex-1" />
          {isSteward && !applying && (
            <Button
              size="sm"
              variant="outline"
              disabled={submit.isPending}
              data-testid="staged-apply"
              onClick={() => {
                setFailure(null);
                submit.mutate(
                  { kind: "apply_corrections", params: { skip_ingest: true } },
                  {
                    onSuccess: (created) => {
                      setApplyJob(created.id);
                    },
                    onError: (error) => {
                      setFailure(
                        error instanceof BffRequestError ? error.message : "could not apply them",
                      );
                    },
                  },
                );
              }}
            >
              Apply them now
            </Button>
          )}
        </span>
        {applyJob !== null && (
          <ApplyProgress
            org={org}
            ds={ds}
            jobId={applyJob}
            onStopped={(state) => {
              setApplyJob(null);
              setFailure(`The apply job ${state}. The decisions are still waiting.`);
            }}
          />
        )}
        {failure && (
          <span className="text-muted-foreground text-xs" role="alert">
            {failure}
          </span>
        )}
      </CardContent>
    </Card>
  );
}

/**
 * The apply job a steward started from the banner, on its compact rail. When it
 * succeeds, the staged count and the queue are read again rather than on the
 * next 15 s poll, so what it drained is reported as it happens.
 */
function ApplyProgress({
  org,
  ds,
  jobId,
  onStopped,
}: {
  org: string;
  ds: string;
  jobId: string;
  onStopped: (state: string) => void;
}) {
  const job = useJob(org, ds, jobId);
  const state = job.data?.state;
  const queryClient = useQueryClient();
  useEffect(() => {
    if (state === "succeeded") {
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "staged"] });
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "review-inbox"] });
    } else if (state === "failed" || state === "canceled") {
      onStopped(state);
    }
  }, [state, queryClient, org, onStopped]);
  return <JobFollow org={org} ds={ds} job={job.data} />;
}

/**
 * What the last verdict became. A single decision is staged and waits for the
 * next apply job; a bulk decision is handed to an apply job of its own.
 */
function LastResult({ result }: { result: { applyJob: string | null } | null }) {
  if (!result) return null;
  return (
    <span
      className="bg-muted text-muted-foreground rounded-full px-2 py-0.5 text-xs font-medium"
      data-testid="last-resolution-chip"
      title={
        result.applyJob
          ? "Staged and handed to an apply job, which turns them into rules."
          : "Saved as a staged decision. An apply job turns it into a rule."
      }
    >
      {result.applyJob
        ? "staged: its apply job is running"
        : "staged: waits for the next apply job"}
    </span>
  );
}

/** The steward inbox (design §5.3): triage like a mail client, not form-filling. */
export function ReviewInbox({ org, isSteward }: { org: string; isSteward: boolean }) {
  const ds = useDatasetSlug();
  const [reason, setReason] = useState<string | null>(null);
  const [mergeReview, setMergeReview] = useState<ReviewRow | null>(null);
  // Open is separate from which review: a closing dialog stays mounted, so the
  // primitive can play its exit (#1347). Each opening gets a fresh mount, which
  // is what a fresh draft has always meant here.
  const [mergeOpen, setMergeOpen] = useState(false);
  const [mergeOpenings, setMergeOpenings] = useState(0);
  const [bandKey, setBandKey] = useState<string>("all");
  const band = BANDS.find((b) => b.key === bandKey);
  const bandActive = bandKey !== "all";
  const inbox = useReviewInbox(org, ds, reason, {
    min: band?.min ?? null,
    max: band?.max ?? null,
  });
  // Constant for a snapshot, so the first page is the answer.
  const unscoredHidden = inbox.data?.pages[0]?.unscored_hidden ?? 0;
  const bulk = useBulkResolve(org, ds);
  const [cursor, setCursor] = useState(0);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [lastResult, setLastResult] = useState<{ applyJob: string | null } | null>(null);
  const resolve = useResolveReview(org, ds, () => {
    setLastResult({ applyJob: null });
  });
  const [selectingAll, setSelectingAll] = useState<number | null>(null);
  const [selectionNote, setSelectionNote] = useState<string | null>(null);
  const [pendingBulk, setPendingBulk] = useState<Resolution | null>(null);

  const rows = useMemo(() => (inbox.data?.pages ?? []).flatMap((page) => page.items), [inbox.data]);
  const entityType = useOrgEntityType(org, ds);
  const names = useRecordNames(
    org,
    ds,
    rows.flatMap((row) => [row.rec_a_key, row.rec_b_key]),
    entityType,
  );
  // The queue seen emptying while the steward works it: the one moment on this
  // screen that earns a mark. A queue that loads empty is shown at rest.
  const emptiedSeen = useObservedChange(inbox.data ? rows.length === 0 : undefined);
  const active: ReviewRow | undefined = rows[Math.min(cursor, Math.max(rows.length - 1, 0))];
  // The neighbours' records, fetched before a key lands on them (#1357).
  usePrefetchRecordPairs(org, ds, rows, Math.min(cursor, Math.max(rows.length - 1, 0)));

  // V6: one lookup for every loaded row, not one per row. `useMemo` on the ids
  // rather than passing `rows` straight through, so paging in more rows is what
  // changes the query key — not every unrelated re-render.
  const reviewIds = useMemo(() => rows.map((row) => row.id), [rows]);
  const recommendations = useReviewRecommendations(org, ds, reviewIds);
  const recommend = useRecommendReview(org, ds);
  const recommendBulk = useRecommendBulk(org, ds);
  const [recommendFailure, setRecommendFailure] = useState<string | null>(null);
  const [bulkRecommendNote, setBulkRecommendNote] = useState<string | null>(null);
  // O12a. The inbox has the richest filter state in the product — a reason and
  // a confidence band — which makes it the surface where re-reaching a filter
  // is worth most.
  const savedViews = useSavedViews(org, ds, "reviews");
  const saveView = useSaveView(org, ds, "reviews");
  const deleteView = useDeleteView(org, ds, "reviews");
  const [activeViewId, setActiveViewId] = useState<string | null>(null);
  const [viewFailure, setViewFailure] = useState<string | null>(null);
  const currentDefinition = {
    q: "",
    min: band?.min ?? null,
    max: band?.max ?? null,
    reason,
  };

  /**
   * Ask about the selected pairs.
   *
   * Reports what came back rather than "done": a batch where three pairs could
   * not be judged leaves three blank badges, and a bare success message would
   * let that read as "the model had no opinion" instead of "it was not asked".
   */
  const askBulk = useCallback(() => {
    setBulkRecommendNote(null);
    recommendBulk.mutate([...selected], {
      onSuccess: (result) => {
        setBulkRecommendNote(
          result.answered === result.asked
            ? `Asked about ${String(result.asked)} pairs.`
            : `Answered ${String(result.answered)} of ${String(result.asked)} — the rest could not be judged.`,
        );
      },
      onError: (error) => {
        setBulkRecommendNote(
          error instanceof BffRequestError ? error.message : "could not ask about these pairs",
        );
      },
    });
  }, [recommendBulk, selected]);
  const allLoadedSelected = rows.length > 0 && rows.every((row) => selected.has(row.id));
  const headerCheckbox = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (headerCheckbox.current) {
      headerCheckbox.current.indeterminate = selected.size > 0 && !allLoadedSelected;
    }
  }, [selected.size, allLoadedSelected]);

  const toggleAllLoaded = useCallback(() => {
    setSelectionNote(null);
    setSelected((current) => {
      if (rows.length > 0 && rows.every((row) => current.has(row.id))) {
        return new Set();
      }
      return new Set(rows.map((row) => row.id));
    });
  }, [rows]);

  async function selectWholeFilter() {
    setSelectingAll(0);
    setSelectionNote(null);
    try {
      const { ids, capped } = await fetchReviewIdsMatching(org, ds, reason, setSelectingAll);
      setSelected(new Set(ids));
      setSelectionNote(
        capped
          ? `selection capped at ${String(SELECT_ALL_CAP)} — resolve these, then select again`
          : null,
      );
    } finally {
      setSelectingAll(null);
    }
  }

  const act = useCallback(
    (resolution: Resolution, source: InteractionSource = "click") => {
      if (!active || !isSteward) return;
      // Reported here rather than from a `data-er-action` on the buttons,
      // because this is the one funnel the keyboard shortcuts also take and a
      // button carrying the attribute as well would count one press twice.
      // After the early return, so a disabled-path press records nothing.
      recordAction(REVIEW_ACTIONS[resolution], source);
      resolve.mutate({ reviewId: active.id, resolution });
      setCursor((position) => Math.max(0, Math.min(position, rows.length - 2)));
    },
    [active, isSteward, resolve, rows.length],
  );

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target && ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName)) return;
      if (event.key === "j") {
        setCursor((position) => Math.min(position + 1, rows.length - 1));
      } else if (event.key === "k") {
        setCursor((position) => Math.max(position - 1, 0));
      } else if (event.key === "m") {
        act("match", "keyboard");
      } else if (event.key === "n") {
        act("no_match", "keyboard");
      } else if (event.key === "x") {
        act("dismiss", "keyboard");
      } else if (event.key === "a") {
        toggleAllLoaded();
      } else {
        return;
      }
      event.preventDefault();
    }
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [act, rows.length, toggleAllLoaded]);

  useEffect(() => {
    if (
      cursor >= rows.length - 10 &&
      inbox.hasNextPage &&
      !inbox.isFetchingNextPage &&
      rows.length > 0
    ) {
      void inbox.fetchNextPage();
    }
  }, [cursor, rows.length, inbox]);

  function toggleSelected(reviewId: string) {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(reviewId)) next.delete(reviewId);
      else next.add(reviewId);
      return next;
    });
  }

  const CONFIRM_THRESHOLD = 100;

  function runBulk(resolution: Resolution) {
    bulk.mutate(
      { items: [...selected].map((review_id) => ({ review_id, resolution })) },
      {
        onSuccess: (result) => {
          setLastResult({ applyJob: result.apply_job ?? null });
          setSelected(new Set());
          setSelectionNote(null);
        },
      },
    );
  }

  function bulkResolve(resolution: Resolution) {
    if (selected.size === 0) return;
    // Past the threshold the cost is restated by the person paying it.
    if (selected.size > CONFIRM_THRESHOLD) {
      setPendingBulk(resolution);
      return;
    }
    runBulk(resolution);
  }

  if (inbox.isPending) {
    return <Skeleton className="h-72 w-full" />;
  }

  if (rows.length === 0) {
    return (
      <div className="flex flex-col gap-4">
        <StagedBanner org={org} isSteward={isSteward} />
        <Card>
          <CardContent
            className="text-muted-foreground flex flex-col items-center gap-3 p-12 text-center text-sm"
            data-testid="inbox-empty"
            data-tour="review-queue"
          >
            <span
              key={emptiedSeen}
              className={cn("flex", emptiedSeen > 0 && "animate-mark-in")}
              data-testid="inbox-zero-mark"
            >
              <Inbox className="size-8" />
            </span>
            <p className="text-foreground font-medium">Inbox zero.</p>
            <p>
              {reason
                ? "No open reviews with this reason."
                : bandActive
                  ? "No open reviews in this confidence band."
                  : "The gray band is clear — nothing needs a human right now."}
            </p>
            <UnscoredHidden hidden={unscoredHidden} active={bandActive} />
          </CardContent>
        </Card>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3" data-testid="review-inbox">
      <div className="flex flex-wrap items-center gap-2">
        <ViewsBar
          views={savedViews.data ?? []}
          current={currentDefinition}
          activeId={activeViewId}
          canSave={isSteward}
          busy={saveView.isPending || deleteView.isPending}
          failure={viewFailure}
          onApply={(view) => {
            setViewFailure(null);
            setActiveViewId(view.id);
            setReason(view.definition.reason);
            // Map the saved band back onto the BANDS list, since the selector
            // is keyed by name rather than by bounds.
            const match = BANDS.find(
              (candidate) =>
                (candidate.min ?? null) === view.definition.min &&
                (candidate.max ?? null) === view.definition.max,
            );
            setBandKey(match?.key ?? "all");
          }}
          onSave={(name) => {
            setViewFailure(null);
            saveView.mutate(
              { name, definition: currentDefinition },
              {
                onError: (error) => {
                  setViewFailure(
                    error instanceof BffRequestError ? error.message : "could not save that view",
                  );
                },
              },
            );
          }}
          onDelete={(view) => {
            setViewFailure(null);
            if (view.id === activeViewId) setActiveViewId(null);
            deleteView.mutate(view.id, {
              onError: (error) => {
                setViewFailure(
                  error instanceof BffRequestError ? error.message : "could not delete that view",
                );
              },
            });
          }}
        />

        {isSteward && (
          <input
            ref={headerCheckbox}
            type="checkbox"
            checked={allLoadedSelected}
            onChange={toggleAllLoaded}
            aria-label={
              allLoadedSelected ? "Clear selection" : `Select all ${String(rows.length)} loaded`
            }
            title="Select all loaded (a)"
            className="size-4"
            data-testid="select-all-loaded"
          />
        )}
        <select
          value={reason ?? ""}
          onChange={(event) => {
            setReason(event.target.value || null);
            setCursor(0);
          }}
          className="border-input bg-background h-9 rounded-md border px-2 text-sm"
          aria-label="Filter by reason"
          data-testid="reason-filter"
        >
          <option value="">all reasons</option>
          {REASONS.map((value) => (
            <option key={value} value={value}>
              {value.replaceAll("_", " ")}
            </option>
          ))}
        </select>
        <select
          value={bandKey}
          onChange={(event) => {
            setBandKey(event.target.value);
            setCursor(0);
          }}
          className="border-input bg-background h-9 rounded-md border px-2 text-sm"
          aria-label="Filter by confidence"
          data-testid="band-filter"
        >
          {BANDS.map((b) => (
            <option key={b.key} value={b.key}>
              {b.label}
            </option>
          ))}
        </select>
        <LastResult result={lastResult} />
        <UnscoredHidden hidden={unscoredHidden} active={bandActive} />
        <span className="flex-1" />
        {isSteward && selected.size > 0 && (
          <div className="flex items-center gap-1.5" data-testid="bulk-bar">
            <span className="text-muted-foreground text-xs">{selected.size} selected</span>
            <Button
              size="sm"
              onClick={() => {
                bulkResolve("match");
              }}
              disabled={bulk.isPending}
              data-er-action="review.bulk.match"
              data-testid="bulk-match"
            >
              <Check /> Match all
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                bulkResolve("no_match");
              }}
              disabled={bulk.isPending}
              data-er-action="review.bulk.no_match"
              data-testid="bulk-no-match"
            >
              <X /> Not matches
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                bulkResolve("dismiss");
              }}
              disabled={bulk.isPending}
            >
              <SkipForward /> Dismiss all
            </Button>
            {/* V6's bulk half, beside the resolve actions but deliberately NOT
                one of them: this asks, it does not decide. Separated by a rule
                so it does not read as a fourth verdict. */}
            <span className="bg-border mx-1 h-5 w-px" aria-hidden />
            <Button
              size="sm"
              variant="outline"
              onClick={askBulk}
              disabled={recommendBulk.isPending || selected.size > MAX_BULK}
              title={
                selected.size > MAX_BULK
                  ? `Select at most ${String(MAX_BULK)} to ask about at once`
                  : undefined
              }
              data-er-action="review.bulk.recommend"
              data-testid="bulk-recommend"
            >
              <Sparkles />
              {recommendBulk.isPending ? "Asking…" : `Ask AI (${String(selected.size)})`}
            </Button>
          </div>
        )}
        {bulkRecommendNote !== null && (
          <p className="text-muted-foreground text-xs" data-testid="bulk-recommend-note">
            {bulkRecommendNote}
          </p>
        )}
      </div>

      {isSteward && allLoadedSelected && inbox.hasNextPage && (
        <Card className="border-primary/30" data-testid="select-all-banner">
          <CardContent className="flex flex-wrap items-center gap-2 p-3 text-sm">
            <span>All {rows.length} loaded reviews are selected — more match this filter.</span>
            <Button
              size="sm"
              variant="outline"
              disabled={selectingAll !== null}
              onClick={() => {
                void selectWholeFilter();
              }}
              data-testid="select-whole-filter"
            >
              {selectingAll !== null
                ? `collecting… ${String(selectingAll)}`
                : `Select everything matching this filter (up to ${String(SELECT_ALL_CAP)})`}
            </Button>
          </CardContent>
        </Card>
      )}
      {selectionNote && (
        <p className="text-muted-foreground text-xs" data-testid="selection-note">
          {selectionNote}
        </p>
      )}

      <ConfirmTyped
        open={pendingBulk !== null}
        title={`Resolve ${String(selected.size)} reviews`}
        description={
          pendingBulk === "match"
            ? "Every selected pair is asserted as a match and reconciled together."
            : pendingBulk === "no_match"
              ? "Every selected pair is asserted as never-a-match and reconciled together."
              : "Every selected review is dismissed without writing an assertion."
        }
        expected={String(selected.size)}
        confirmLabel={
          pendingBulk === "match"
            ? "Match all"
            : pendingBulk === "no_match"
              ? "Resolve as not matches"
              : "Dismiss all"
        }
        onConfirm={() => {
          if (pendingBulk) runBulk(pendingBulk);
          setPendingBulk(null);
        }}
        onCancel={() => {
          setPendingBulk(null);
        }}
      />

      {mergeReview !== null && (
        <MergeGroupDialog
          key={mergeOpenings}
          org={org}
          review={mergeReview}
          open={mergeOpen}
          onClose={() => {
            setMergeOpen(false);
          }}
          onMerged={() => {
            // The bundle carries the review's own match resolution, so the
            // inbox treats this like a verdict: the staged chip moves and the
            // cursor settles on the next item.
            setLastResult({ applyJob: null });
            setMergeOpen(false);
            setCursor((position) => Math.max(0, Math.min(position, rows.length - 2)));
          }}
        />
      )}

      <StagedBanner org={org} isSteward={isSteward} />

      {/* Desktop: queue list + decision panel. */}
      <div className="hidden min-h-0 flex-1 gap-4 lg:grid lg:grid-cols-[minmax(20rem,2fr)_3fr]">
        <div className="min-h-0 overflow-y-auto rounded-xl border" data-testid="review-list">
          {rows.map((row, index) => (
            <div
              key={row.id}
              className={cn(
                "flex cursor-pointer items-center gap-2 border-b px-3 py-2.5 text-sm last:border-0",
                index === cursor && "bg-accent",
              )}
              onClick={() => {
                setCursor(index);
              }}
              data-testid={`review-row-${row.id}`}
              aria-current={index === cursor ? "true" : undefined}
            >
              {isSteward && (
                <input
                  type="checkbox"
                  checked={selected.has(row.id)}
                  onChange={() => {
                    toggleSelected(row.id);
                  }}
                  onClick={(event) => {
                    event.stopPropagation();
                  }}
                  aria-label={`Select ${row.id}`}
                  className="size-4"
                />
              )}
              <div className="min-w-0 flex-1">
                {/* The line is always there, empty until a name lands, so a
                    row never changes height under a steward's cursor. */}
                <div className="h-5 truncate text-sm font-medium" data-testid="review-row-names">
                  {pairTitle(names.get(row.rec_a_key ?? ""), names.get(row.rec_b_key ?? ""))}
                </div>
                <div className="text-muted-foreground truncate font-mono text-xs">
                  {row.rec_a_key} · {row.rec_b_key}
                </div>
                <div className="text-muted-foreground text-xs">
                  {row.reason.replaceAll("_", " ")}
                </div>
              </div>
              <span className="text-muted-foreground text-xs tabular-nums">
                {confidenceLabel(row.confidence)}
              </span>
            </div>
          ))}
          {inbox.isFetchingNextPage && (
            <p className="text-muted-foreground p-2 text-center text-xs">loading more…</p>
          )}
        </div>
        {active && (
          <DecisionPanel
            org={org}
            review={active}
            disabled={!isSteward || resolve.isPending}
            onResolve={act}
            onOpenMerge={
              isSteward && active.rec_a_key !== null && active.rec_b_key !== null
                ? () => {
                    setMergeReview(active);
                    setMergeOpenings((count) => count + 1);
                    setMergeOpen(true);
                  }
                : undefined
            }
            showKeyHints
            recommendation={
              <RecommendationBadge
                recommendation={recommendations.data?.[active.id]}
                // Reading an opinion is free; asking for one spends a tenant's
                // tokens, so the request sits behind the same role as the write
                // it precedes.
                canRequest={isSteward}
                busy={recommend.isPending}
                failure={recommendFailure}
                onRequest={() => {
                  setRecommendFailure(null);
                  recommend.mutate(active.id, {
                    onError: (error) => {
                      setRecommendFailure(
                        error instanceof BffRequestError
                          ? error.message
                          : "could not get a recommendation",
                      );
                    },
                  });
                }}
              />
            }
          />
        )}
      </div>

      {/* Mobile: one swipeable card + the accessible button bar. It is the
          phone's decision panel, so it carries the same tour anchor; only the
          rendered one is ever pointed at. */}
      <div
        className="flex min-h-0 flex-1 flex-col gap-3 lg:hidden"
        data-tour={active ? "review-decision" : undefined}
      >
        {active && (
          <>
            <SwipeCard key={active.id} org={org} review={active} onResolve={act} />
            <div className="grid grid-cols-3 gap-2" data-testid="mobile-action-bar">
              <Button
                disabled={!isSteward || resolve.isPending}
                onClick={() => {
                  act("match");
                }}
              >
                <Check /> Match
              </Button>
              <Button
                variant="outline"
                disabled={!isSteward || resolve.isPending}
                onClick={() => {
                  act("no_match");
                }}
              >
                <X /> No
              </Button>
              <Button
                variant="ghost"
                disabled={!isSteward || resolve.isPending}
                onClick={() => {
                  act("dismiss");
                }}
              >
                <SkipForward /> Skip
              </Button>
            </div>
            <p className="text-muted-foreground text-center text-xs">
              {rows.length} open · swipe right to match, left to reject
            </p>
          </>
        )}
      </div>
    </div>
  );
}
