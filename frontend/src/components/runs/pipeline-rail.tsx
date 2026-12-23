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
    <p className="text-muted-foreground min-h-5 text-sm" role="status" title={text}>
      <span
        key={seen}
        className={cn("block truncate", seen > 0 && "animate-rise-in")}
        data-testid="rail-summary"
      >
        {text}
      </span>
    </p>
  );
}

/**
 * What a finished station reported, on one line under its name.
 *
 * The line's box is reserved from the first render, empty or not, so a
 * station never changes height when its result lands — the WebKit trap again:
 * a reader parked at the foot of the page must stay there. The words rise in
 * only when a poll (or a replay) is seen to bring them; a page opened on a
 * finished run shows them at rest.
 */
function ResultLine({ station }: { station: Station }) {
  const text = station.result?.short ?? null;
  const seen = useObservedChange(text);
  return (
    <span
      className="text-foreground/80 col-span-2 block min-h-4 max-w-full truncate text-xs tabular-nums @xl/rail:col-span-1"
      title={station.result?.long}
    >
      <span
        key={seen}
        className={cn("inline-block", seen > 0 && text !== null && "animate-rise-in")}
        data-testid={`rail-result-${station.id}`}
      >
        {text ?? "\u00a0"}
      </span>
    </span>
  );
}

/**
 * The full rail, for the run page: a station per task with its name, its
 * words and what it reported. Across the card when it is wide enough, down it
 * on a phone, by a container query rather than a breakpoint, so it fits
 * wherever it is put.
 *
 * Each station is a button that opens its panel (`StepPanel`): what the step
 * does, and what it did on this run. Opening one is a disclosure, not a lake
 * change, and is often done from the keyboard, so it does not animate
 * (motion.md: a keyboard-initiated action is a disqualifier).
 */
export function PipelineRail({
  tasks,
  jobState,
  autoMergedPairs,
  selected,
  onSelect,
}: {
  tasks: readonly TaskRow[];
  jobState: string;
  autoMergedPairs?: number | null | undefined;
  /** The station whose panel is open, by task id. */
  selected?: string | null;
  /** Without it the stations are not selectable (a still rail). */
  onSelect?: (taskId: string | null) => void;
}) {
  const list = stations(tasks, { autoMergedPairs });
  return (
    <div className="@container/rail flex flex-col gap-3" data-testid="pipeline-rail">
      {list.length > 0 && (
        <ol
          className="grid grid-cols-1 @xl/rail:auto-cols-fr @xl/rail:grid-flow-col"
          aria-label="Run steps"
        >
          {list.map((station, index) => {
            const open = selected === station.id;
            const body = (
              <>
                <span
                  className={cn(
                    "text-sm break-words",
                    (station.look === "running" || station.look === "failed") && "font-medium",
                    station.look === "waiting" && "text-muted-foreground",
                    open && "text-brand-ink decoration-brand underline underline-offset-4",
                  )}
                >
                  {station.label}
                </span>
                <span className="text-muted-foreground text-right text-xs tabular-nums @xl/rail:text-center">
                  {station.look === "running" ? (
                    <>
                      <span className="sr-only">{station.status}</span>
                      <Working className="text-foreground align-middle" />
                    </>
                  ) : (
                    station.status
                  )}
                </span>
                <ResultLine station={station} />
              </>
            );
            return (
              <li
                key={station.id}
                className="relative flex items-start gap-3 pb-4 last:pb-0 @xl/rail:flex-col @xl/rail:items-center @xl/rail:gap-1.5 @xl/rail:pb-0 @xl/rail:text-center"
                data-testid={`rail-station-${station.id}`}
              >
                <Mark station={station} last={index === list.length - 1} />
                {onSelect ? (
                  <button
                    type="button"
                    className="focus-visible:ring-ring -mx-1 -mt-1 grid min-h-11 min-w-0 flex-1 grid-cols-[1fr_auto] content-start gap-x-2 rounded-md px-1 pt-1 text-left outline-none focus-visible:ring-2 @xl/rail:w-full @xl/rail:grid-cols-1 @xl/rail:justify-items-center @xl/rail:gap-0.5 @xl/rail:text-center"
                    aria-expanded={open}
                    aria-controls="run-step-panel"
                    onClick={() => {
                      onSelect(open ? null : station.id);
                    }}
                    data-testid={`rail-open-${station.id}`}
                  >
                    {body}
                  </button>
                ) : (
                  <span className="grid min-w-0 flex-1 grid-cols-[1fr_auto] gap-x-2 @xl/rail:grid-cols-1 @xl/rail:justify-items-center @xl/rail:gap-0.5">
                    {body}
                  </span>
                )}
              </li>
            );
          })}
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
export function CompactRail({
  tasks,
  jobState,
  className,
}: {
  tasks: readonly TaskRow[];
  jobState: string;
  className?: string | undefined;
}) {
  const list = stations(tasks);
  return (
    <span
      className={cn("flex min-w-0 flex-1 items-center gap-3", className)}
      data-testid="compact-rail"
    >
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

/**
 * For a strip that also carries a name and "Watch": the marks never shrink, so
 * on a phone the rail takes a line of its own instead of running under them.
 */
export const RAIL_OWN_LINE = "max-sm:order-last max-sm:basis-full";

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
  className,
}: {
  org: string;
  ds: string;
  job: Pick<JobRow, "id" | "state">;
  className?: string | undefined;
}) {
  const tasks = useJobTasks(org, ds, job.id, ACTIVE_JOB.has(job.state));
  if (tasks.isPending) return <span className={cn("min-h-5 min-w-0 flex-1", className)} />;
  return <CompactRail tasks={tasks.data ?? []} jobState={job.state} className={className} />;
}
