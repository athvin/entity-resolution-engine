"use client";

import { useState } from "react";
import Link from "next/link";
import { ChevronDown, FileOutput, Send, Trash2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusChip, type StatusTone } from "@/components/ui/status-chip";
import { BffRequestError } from "@/lib/api/client";
import {
  AFTER_RUN,
  bindingCaveat,
  deliveryAction,
  deliverySummary,
  deliveryTriggerLabel,
  describeKinds,
  describeSize,
  describeTrigger,
  failureReason,
  journalRuns,
  resultKindLabel,
  type Binding,
  type DeliveryRow,
  type PipelineLive,
} from "@/lib/domain/bindings";
import { connectionLabel, connectionTarget, type Connection } from "@/lib/domain/connections";
import { relativeTime, shortId } from "@/lib/format";
import { useDeleteBinding, useDeliver, useDeliveries } from "@/lib/query/bindings";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

/** How many runs the journal lists; the rest are one request away. */
const JOURNAL_RUNS = 5;

function errorText(cause: unknown): string {
  if (cause instanceof BffRequestError && cause.status === 409) {
    return "No run has succeeded yet — there is nothing to deliver until one does.";
  }
  return cause instanceof BffRequestError ? cause.message : "that did not work";
}

/** A journal row's state as the chip that says it, in the server's own word. */
function rowTone(state: string): StatusTone {
  if (state === "sent") return "positive";
  if (state === "failed") return "negative";
  if (state === "queued") return "brand";
  return "neutral";
}

/**
 * One result kind of one run: where it went, or why it did not. `repeated`
 * is a failure whose detail the row above already printed — one refusal
 * usually stops every kind of a run, and saying it once is enough.
 */
function JournalRow({ row, repeated }: { row: DeliveryRow; repeated: boolean }) {
  const reason = row.state === "failed" ? failureReason(row.error_class) : null;
  return (
    <li
      className="flex flex-col gap-0.5"
      data-testid="pipeline-journal-row"
      data-kind={row.kind}
      data-state={row.state}
    >
      <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <StatusChip tone={rowTone(row.state)}>{row.state}</StatusChip>
        <span>
          <span className="font-medium">{resultKindLabel(row.kind)}</span>
          {row.state === "sent" && row.rows != null && (
            <span className="text-muted-foreground tabular-nums">
              {" · "}
              {row.rows.toLocaleString("en-US")} row{row.rows === 1 ? "" : "s"}
              {row.bytes != null && ` · ${describeSize(row.bytes)}`}
            </span>
          )}
          {reason && (
            <>
              <span className="text-muted-foreground"> · </span>
              {reason.label}
            </>
          )}
          {row.attempts > 1 && (
            <span className="text-muted-foreground tabular-nums">
              {" · "}after {row.attempts} attempts
            </span>
          )}
        </span>
      </span>
      {row.state === "sent" && row.location && (
        <span
          className="text-muted-foreground font-mono break-all"
          title={row.sha256 ? `SHA-256 ${row.sha256}` : undefined}
        >
          {row.location}
        </span>
      )}
      {row.state === "failed" && row.error_detail && !repeated && (
        <span className="text-muted-foreground font-mono wrap-anywhere">{row.error_detail}</span>
      )}
    </li>
  );
}

/**
 * A destination's delivery journal, a compact list per run: each result kind
 * sent with its rows, size and location, or failed with why. Read when
 * opened, and again whenever the destination's last delivery moves.
 */
function DeliveryJournal({
  org,
  ds,
  bindingId,
  stamp,
  now,
}: {
  org: string;
  ds: string;
  bindingId: string;
  stamp: string;
  now: Date;
}) {
  const journal = useDeliveries(org, ds, bindingId, { enabled: true, stamp });
  const runs = journal.data ? journalRuns(journal.data).slice(0, JOURNAL_RUNS) : undefined;
  return (
    <div
      id={`pipeline-journal-${bindingId}`}
      className="flex flex-col gap-3 border-t pt-3 text-xs"
      data-testid="pipeline-destination-journal"
    >
      {runs === undefined ? (
        journal.isError ? (
          <p className="text-negative" role="alert">
            The deliveries could not be loaded — try again in a moment.
          </p>
        ) : (
          <Skeleton className="h-16" />
        )
      ) : runs.length === 0 ? (
        <p className="text-muted-foreground">
          No deliveries yet — each one is listed here once it is queued.
        </p>
      ) : (
        <ol className="flex flex-col gap-3">
          {runs.map((run) => (
            <li
              key={run.run_id}
              className="flex flex-col gap-1.5"
              data-testid="pipeline-journal-run"
            >
              <p className="text-muted-foreground">
                <Link
                  href={`/${org}/${ds}/runs/${run.run_id}`}
                  className="text-brand-ink font-mono underline-offset-4 hover:underline"
                  title={run.run_id}
                >
                  Run {shortId(run.run_id)}
                </Link>
                {" · "}
                {deliveryTriggerLabel(run.trigger)}
                {" · "}
                <time dateTime={run.at} title={run.at}>
                  {relativeTime(run.at, now)}
                </time>
              </p>
              <ul className="flex flex-col gap-1.5">
                {run.rows.map((row, index) => (
                  <JournalRow
                    key={row.id}
                    row={row}
                    repeated={
                      row.state === "failed" &&
                      run.rows
                        .slice(0, index)
                        .some(
                          (above) =>
                            above.state === "failed" && above.error_detail === row.error_detail,
                        )
                    }
                  />
                ))}
              </ul>
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}

/**
 * One file destination (#1605): which results it receives, where and when,
 * and how its last delivery went (#1607) — sent, failed with why, or on its
 * way. A steward delivers now or retries a failure; an admin removes it.
 *
 * Still on first render. The last-delivery line rises in only when a later
 * read shows it changed while the reader was here: a run's delivery landing,
 * or the outcome of one started with the button. Pressing the button moves
 * nothing; the outcome does, when the server reports it.
 */
export function FileDestinationRow({
  org,
  ds,
  binding,
  connection,
  live,
  isAdmin,
  canDeliver,
  now,
  leaving,
  confirming,
  onOpen,
  className,
  onAnimationEnd,
}: {
  org: string;
  ds: string;
  binding: Binding;
  /** The binding's connection, when it is in the org's list. */
  connection: Connection | null;
  live: PipelineLive;
  isAdmin: boolean;
  /** Steward or admin: may deliver now and retry. */
  canDeliver: boolean;
  now: Date;
  leaving: boolean;
  /** Whether this destination's removal is being confirmed. */
  confirming: boolean;
  onOpen: (form: `remove:${string}` | null) => void;
  className?: string | undefined;
  onAnimationEnd?: (() => void) | undefined;
}) {
  const remove = useDeleteBinding(org, ds);
  const deliver = useDeliver(org, ds, binding.id);
  const [error, setError] = useState<string | null>(null);
  const [journalOpen, setJournalOpen] = useState(false);
  const caveat = bindingCaveat(binding, live);
  const last = binding.last_delivery ?? null;
  const stamp = last ? `${last.run_id}:${last.state}:${last.at}` : "none";
  const seen = useObservedChange(stamp);
  const summary = deliverySummary(last);
  // While a job the reader started is on its way and the journal has not
  // caught up, the destination says so; the server's own `queued` wins.
  const pending = deliver.isPending && last?.state !== "queued";
  const action = pending ? null : deliveryAction(last);
  const showDelivery = live.delivery && caveat === null;

  return (
    <li
      className={cn("flex flex-col gap-1.5 p-4", className)}
      onAnimationEnd={onAnimationEnd}
      data-testid={`pipeline-destination-${binding.id}`}
    >
      <p className="flex items-center gap-1.5 text-sm">
        <FileOutput className="text-muted-foreground size-4 shrink-0" aria-hidden />
        <span className="font-medium">
          {connection ? connectionLabel(connection) : "A connection no longer listed"}
        </span>
        <span className="text-muted-foreground text-xs uppercase">{binding.format}</span>
      </p>
      <p className="text-xs">{describeKinds(binding.result_kinds)}</p>
      <p className="text-muted-foreground font-mono text-xs break-all">
        {connection ? connectionTarget(connection) : ""}
        {binding.path_template}
      </p>
      <p className="text-xs">{describeTrigger(binding.trigger)}</p>
      {caveat ? (
        <span className="flex flex-wrap items-center gap-2 text-xs">
          <StatusChip tone={caveat.tone}>{caveat.label}</StatusChip>
          <span className="text-muted-foreground">{caveat.detail}</span>
        </span>
      ) : (
        <div
          key={seen}
          className={cn("flex flex-col gap-1 text-xs", seen > 0 && "animate-rise-in")}
          data-testid="pipeline-destination-delivery"
          data-state={pending ? "pending" : (last?.state ?? "none")}
          data-watched={seen > 0 ? "true" : "false"}
        >
          {pending ? (
            <span className="flex flex-wrap items-center gap-2">
              <StatusChip tone="brand">Delivering</StatusChip>
              <span className="text-muted-foreground">
                Queued — the outcome shows here when the job finishes
              </span>
            </span>
          ) : summary === null || last === null ? (
            <p className="text-muted-foreground">
              Nothing delivered yet —{" "}
              {binding.trigger === AFTER_RUN
                ? "the next successful run sends the first."
                : "the first goes out on its schedule."}
            </p>
          ) : (
            <>
              <span className="flex flex-wrap items-center gap-2">
                <StatusChip tone={summary.tone}>{summary.label}</StatusChip>
                <span>{summary.summary}</span>
              </span>
              {summary.reason && (
                <p data-testid="pipeline-destination-reason">
                  <span className="font-medium">{summary.reason.label}</span>
                  {summary.reason.detail && (
                    <span className="text-muted-foreground"> — {summary.reason.detail}</span>
                  )}
                </p>
              )}
              <p className="text-muted-foreground">
                Last delivery{" "}
                <time dateTime={last.at} title={last.at}>
                  {relativeTime(last.at, now)}
                </time>
                {" · run "}
                <span className="font-mono" title={last.run_id}>
                  {shortId(last.run_id)}
                </span>
              </p>
            </>
          )}
        </div>
      )}

      {!leaving && !confirming && (showDelivery || isAdmin) && (
        <div className="flex flex-wrap gap-2">
          {showDelivery && canDeliver && action && (
            <Button
              variant="outline"
              data-testid="pipeline-destination-deliver"
              onClick={() => {
                setError(null);
                deliver.mutateAsync(action.body).catch((cause: unknown) => {
                  setError(errorText(cause));
                });
              }}
            >
              <Send /> {action.label}
            </Button>
          )}
          {showDelivery && (last !== null || pending) && (
            <Button
              variant="ghost"
              aria-expanded={journalOpen}
              aria-controls={`pipeline-journal-${binding.id}`}
              data-testid="pipeline-destination-journal-toggle"
              onClick={() => {
                setJournalOpen((open) => !open);
              }}
            >
              <ChevronDown className={cn(journalOpen && "rotate-180")} aria-hidden />
              Deliveries
            </Button>
          )}
          {isAdmin && (
            <Button
              variant="ghost"
              data-testid="pipeline-destination-remove"
              onClick={() => {
                setError(null);
                onOpen(`remove:${binding.id}`);
              }}
            >
              <Trash2 /> Remove
            </Button>
          )}
        </div>
      )}
      {error && (
        <p className="text-negative text-sm" role="alert">
          {error}
        </p>
      )}
      {journalOpen && showDelivery && (
        <DeliveryJournal org={org} ds={ds} bindingId={binding.id} stamp={stamp} now={now} />
      )}
      {confirming && (
        <div className="flex flex-wrap items-center gap-2 border-t pt-3">
          <span className="text-sm">Stop delivering here?</span>
          <Button
            variant="destructive"
            data-testid="pipeline-destination-remove-confirm"
            disabled={remove.isPending}
            onClick={() => {
              remove
                .mutateAsync(binding.id)
                .then(() => {
                  onOpen(null);
                })
                .catch((cause: unknown) => {
                  setError(errorText(cause));
                });
            }}
          >
            Remove
          </Button>
          <Button
            variant="ghost"
            onClick={() => {
              onOpen(null);
            }}
          >
            Keep it
          </Button>
        </div>
      )}
    </li>
  );
}
