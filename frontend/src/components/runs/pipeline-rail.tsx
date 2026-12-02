"use client";

import { Check, Minus, X } from "lucide-react";

import { Working } from "@/components/ui/working";
import { railSummary, stations, type Station } from "@/lib/domain/pipeline";
import { useJobTasks, type JobRow, type TaskRow } from "@/lib/query/hooks";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

/**
 * A run's task ledger as a rail of stations (design §5.4's live stage
 * checklist), from `lib/domain/pipeline`.
 *
 * The rule for its motion is motion.md's "Seen while watching": the first
 * render is a still picture of where the run is, and a station moves only
 * when a poll shows its state changed while the page was being watched. So a
 * run opened half-way through shows half a rail at rest, and the next station
 * to finish marks itself as it does. Nothing is filled in between polls: the
 * rail never shows progress the ledger has not reported.
 *
 * Where a station is shows in its mark, the weight of its name and its words,
 * and the state colour repeats what the mark already says (design §3.3):
 * - hollow: not started;
 * - a dot: running (brand);
 * - filled with a check: done (positive);
 * - a heavy cross: failed (negative).
 */

/** The glyph for a station's look, inside a mark whose box never changes. */
function Glyph({ station }: { station: Station }) {
  switch (station.look) {
    case "done":
      return (
        <span className="bg-positive text-background flex size-4 items-center justify-center rounded-full">
          <Check className="size-3" strokeWidth={3} />
        </span>
      );
    case "running":
      return <span className="bg-brand size-2.5 rounded-full" />;
    case "failed":
      return (
        <span className="border-negative bg-card text-negative flex size-4 items-center justify-center rounded-full border-2">
          <X className="size-2.5" strokeWidth={3} />
        </span>
      );
    case "skipped":
      return <Minus className="text-muted-foreground size-3.5" />;
    case "stopped":
      return <span className="bg-muted-foreground size-2 rounded-[2px]" />;
    case "waiting":
      return <span className="border-muted-foreground bg-card size-3 rounded-full border" />;
  }
}

/**
 * One station's mark, plus the connector that leads from it to the next.
 *
 * The mark's box is a fixed 16px span at every state; only the glyph inside it
 * changes, so nothing around it moves and no element changes type (the WebKit
 * scroll trap: replacing an in-flow element moves a reader parked at the foot
 * of the page). A seen change re-keys the glyph, which plays `mark-in` once.
 * A failure is the exception: it is said with weight, a label and a reason,
 * not motion.
 */
function Mark({ station, last }: { station: Station; last: boolean }) {
  const seen = useObservedChange(station.state);
  const moved = seen > 0;
  return (
    <>
      <span className="bg-card relative z-10 flex size-4 shrink-0 items-center justify-center">
        <span
          key={seen}
          className={cn(
            "flex items-center justify-center",
            moved && station.look !== "failed" && "animate-mark-in",
          )}
          data-testid={`rail-mark-${station.id}`}
          data-look={station.look}
        >
          <Glyph station={station} />
        </span>
      </span>
      {!last && (
        // From this mark's centre to the next one's: across in the wide
        // layout, down in the narrow one. Its fill is the ledger saying this
        // station is done; when that is seen to happen, the fill grows along
        // the line once.
        <span
          aria-hidden="true"
          className="bg-border absolute top-4 bottom-0 left-2 w-px @xl/rail:top-2 @xl/rail:right-[calc(-50%+0.5rem)] @xl/rail:bottom-auto @xl/rail:left-[calc(50%+0.5rem)] @xl/rail:h-px @xl/rail:w-auto"
        >
          {station.look === "done" && (
            <span
              key={seen}
              className={cn(
                "bg-positive absolute inset-0 origin-top @xl/rail:origin-left",
                moved && "animate-rail-fill-y @xl/rail:animate-rail-fill",
              )}
            />
          )}
        </span>
      )}
    </>
  );
}

/** The line under the rail: where the run is, in words, moved when it changes. */
function Summary({ text }: { text: string }) {
  const seen = useObservedChange(text);
  return (
    // One line, truncated, so its height is the same whatever it says. It
    // moves without fading, because it is muted text (motion.md, Trap 3).
    <p className="text-muted-foreground min-h-5 truncate text-sm" role="status" title={text}>
      <span
        key={seen}
        className={cn("inline-block", seen > 0 && "animate-rise-in")}
        data-testid="rail-summary"
      >
        {text}
      </span>
    </p>
  );
}

/**
 * The full rail, for the run page: a station per task with its name and its
 * words. Across the card when it is wide enough, down it on a phone, by a
 * container query rather than a breakpoint, so it fits wherever it is put.
 */
export function PipelineRail({ tasks, jobState }: { tasks: readonly TaskRow[]; jobState: string }) {
  const list = stations(tasks);
  return (
    <div className="@container/rail flex flex-col gap-3" data-testid="pipeline-rail">
      {list.length > 0 && (
        <ol
          className="grid grid-cols-1 @xl/rail:auto-cols-fr @xl/rail:grid-flow-col"
          aria-label="Run steps"
        >
          {list.map((station, index) => (
            <li
              key={station.id}
              className="relative flex items-start gap-3 pb-4 last:pb-0 @xl/rail:flex-col @xl/rail:items-center @xl/rail:gap-1.5 @xl/rail:pb-0 @xl/rail:text-center"
              data-testid={`rail-station-${station.id}`}
            >
              <Mark station={station} last={index === list.length - 1} />
              <span className="flex min-w-0 flex-1 items-baseline gap-2 @xl/rail:flex-col @xl/rail:items-center @xl/rail:gap-0.5">
                <span
                  className={cn(
                    "text-sm break-words",
                    (station.look === "running" || station.look === "failed") && "font-medium",
                    station.look === "waiting" && "text-muted-foreground",
                  )}
                >
                  {station.label}
                </span>
                <span className="text-muted-foreground ml-auto text-xs tabular-nums @xl/rail:ml-0">
                  {station.look === "running" ? (
                    <>
                      <span className="sr-only">{station.status}</span>
                      <Working className="text-foreground align-middle" />
                    </>
                  ) : (
                    station.status
                  )}
                </span>
              </span>
            </li>
          ))}
        </ol>
      )}
      <Summary text={railSummary(list, jobState)} />
    </div>
  );
}

/**
 * The compact rail, for the strips that point at a run: one small mark per
 * task and the summary beside them. Never vertical; seven marks fit a phone.
 */
export function CompactRail({ tasks, jobState }: { tasks: readonly TaskRow[]; jobState: string }) {
  const list = stations(tasks);
  return (
    <span className="flex min-w-0 flex-1 items-center gap-3" data-testid="compact-rail">
      {list.length > 0 && (
        <span className="flex shrink-0 items-center" aria-hidden="true">
          {list.map((station, index) => (
            <CompactMark key={station.id} station={station} first={index === 0} />
          ))}
        </span>
      )}
      <span className="min-w-0 flex-1">
        <Summary text={railSummary(list, jobState)} />
      </span>
    </span>
  );
}

function CompactMark({ station, first }: { station: Station; first: boolean }) {
  const seen = useObservedChange(station.state);
  return (
    <>
      {!first && <span className="bg-border h-px w-2" />}
      <span
        key={seen}
        className={cn(
          "size-2 rounded-full",
          station.look === "done" && "bg-positive",
          station.look === "running" && "bg-brand ring-brand/30 ring-2",
          station.look === "failed" && "border-negative border-2",
          (station.look === "waiting" ||
            station.look === "skipped" ||
            station.look === "stopped") &&
            "border-muted-foreground border",
          seen > 0 && station.look !== "failed" && "animate-mark-in",
        )}
      />
    </>
  );
}

const ACTIVE_JOB = new Set(["queued", "dispatching", "running", "retrying", "canceling"]);

/**
 * The compact rail for one job, reading that job's own ledger: what the runs
 * page and the dashboard put on their active-job strips in place of
 * `job.progress`, which nothing produces. While the ledger loads it holds the
 * line's height and says nothing, rather than guess.
 */
export function JobRail({
  org,
  ds,
  job,
}: {
  org: string;
  ds: string;
  job: Pick<JobRow, "id" | "state">;
}) {
  const tasks = useJobTasks(org, ds, job.id, ACTIVE_JOB.has(job.state));
  if (tasks.isPending) return <span className="min-h-5 min-w-0 flex-1" />;
  return <CompactRail tasks={tasks.data ?? []} jobState={job.state} />;
}
