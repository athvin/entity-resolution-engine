"use client";

import { useEffect, useMemo, useState } from "react";
import { Play, Square, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { stations, type Station } from "@/lib/domain/pipeline";
import { nextBoundary, replayAt, replayPlan, type ReplayPlan } from "@/lib/domain/run-replay";
import { ledgerNotes, spanWords, stepGuide } from "@/lib/domain/run-steps";
import type { TaskRow } from "@/lib/query/hooks";
import { useMotionAllowed } from "@/lib/use-motion";
import { PipelineRail } from "./pipeline-rail";

/**
 * The run page's Steps card: the rail, the panel of whichever step the reader
 * opens, and Replay.
 *
 * The rail answers "where is this run"; the panel answers "what is this step
 * doing, and what did it do here", from `run-steps.ts`; Replay answers "what
 * did this run look like", for a reader who was not watching (`run-replay.ts`).
 */
export function RunSteps({
  tasks,
  pending,
  jobState,
  jobActive,
  autoMergedPairs,
}: {
  tasks: readonly TaskRow[];
  /** The ledger's first read has not landed. */
  pending: boolean;
  jobState: string;
  /** The job can still move: the live rail is the show, and Replay is not offered. */
  jobActive: boolean;
  autoMergedPairs?: number | null | undefined;
}) {
  const [selected, setSelected] = useState<string | null>(null);
  const replay = useReplay(tasks, !jobActive && !pending);
  const list = stations(tasks, { autoMergedPairs });
  const index = list.findIndex((station) => station.id === selected);
  const open = index >= 0 ? list[index] : undefined;

  return (
    <Card data-testid="job-stages">
      <CardHeader className="flex flex-row flex-wrap items-center gap-x-3 gap-y-1 p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Steps
        </CardTitle>
        {replay.plan && replay.playing && (
          <span className="text-muted-foreground text-xs" data-testid="replay-status">
            Replaying the recorded {spanWords(replay.plan.recordedMs)} in{" "}
            {spanWords(replay.plan.totalMs)}
          </span>
        )}
        <span className="flex-1" />
        {replay.available && (
          <Button
            variant="ghost"
            size="sm"
            onClick={replay.playing ? replay.stop : replay.start}
            data-testid="replay-run"
          >
            {replay.playing ? (
              <>
                <Square className="size-3.5" aria-hidden="true" /> Stop
              </>
            ) : (
              <>
                <Play className="size-3.5" aria-hidden="true" /> Replay
              </>
            )}
          </Button>
        )}
      </CardHeader>
      <CardContent className="p-4 pt-2 lg:p-6 lg:pt-3">
        {pending ? (
          <Skeleton className="h-16 w-full" />
        ) : (
          <>
            <PipelineRail
              tasks={replay.tasks}
              jobState={replay.playing ? "running" : jobState}
              autoMergedPairs={autoMergedPairs}
              selected={selected}
              onSelect={setSelected}
            />
            {open ? (
              <StepPanel
                station={open}
                position={index + 1}
                total={list.length}
                onClose={() => {
                  setSelected(null);
                }}
              />
            ) : (
              list.length > 0 && (
                <p className="text-muted-foreground mt-2 text-xs">
                  Select a step to see what it does and what it did on this run.
                </p>
              )
            )}
          </>
        )}
      </CardContent>
    </Card>
  );
}

/** Where a station is, in words, for its panel's heading line. */
function whereWords(station: Station): string {
  switch (station.look) {
    case "waiting":
      return "Not started";
    case "running":
      return "Running now";
    case "done":
      return station.task.outcome === "no_op" ? "Done, nothing to do" : "Done";
    case "failed":
      return station.status;
    case "skipped":
      return station.status;
    case "stopped":
      return "Canceled";
  }
}

/**
 * One step, opened: what it does on every run, then what it did on this one.
 * Everything under "On this run" comes from the step's own ledger row.
 */
function StepPanel({
  station,
  position,
  total,
  onClose,
}: {
  station: Station;
  position: number;
  total: number;
  onClose: () => void;
}) {
  const guide = stepGuide(station.id);
  const notes = ledgerNotes(station.task);
  const facts = [station.result?.long, ...notes].filter(
    (line): line is string => typeof line === "string" && line.length > 0,
  );
  const failure = station.look === "failed" ? station.task.error_detail : null;
  return (
    <section
      id="run-step-panel"
      className="border-border mt-4 border-t pt-4"
      aria-label={`Step ${String(position)}: ${station.label}`}
      data-testid="run-step-panel"
    >
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h3 className="text-sm font-semibold">
          <span className="text-muted-foreground tabular-nums">
            {position} of {total}
          </span>{" "}
          {station.label}
        </h3>
        <span className="text-muted-foreground text-xs">{whereWords(station)}</span>
        {station.label.toLowerCase() !== station.id && (
          <code
            className="text-muted-foreground font-mono text-[11px]"
            title="The task's id in the ledger"
          >
            {station.id}
          </code>
        )}
        <span className="flex-1" />
        <Button
          variant="ghost"
          size="icon"
          className="size-8"
          onClick={onClose}
          aria-label="Close this step"
          data-testid="run-step-close"
        >
          <X className="size-4" />
        </Button>
      </div>
      {guide.does && <p className="mt-2 max-w-prose text-sm">{guide.does}</p>}
      <h4 className="text-muted-foreground mt-4 text-xs font-medium tracking-wide uppercase">
        On this run
      </h4>
      {facts.length > 0 ? (
        <ul className="mt-1.5 flex max-w-prose flex-col gap-1 text-sm" data-testid="run-step-facts">
          {facts.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      ) : (
        <p className="text-muted-foreground mt-1.5 text-sm">
          {station.look === "waiting"
            ? "It has not started yet."
            : station.look === "running"
              ? "It is running; what it reports lands when it finishes."
              : "It reported nothing more than its state."}
        </p>
      )}
      {failure && (
        <pre
          className="bg-muted text-foreground mt-3 max-h-48 overflow-auto rounded-md p-3 font-mono text-xs whitespace-pre-wrap"
          data-testid="run-step-error"
        >
          {failure}
        </pre>
      )}
    </section>
  );
}

/**
 * Replay's clock. `available` only for a finished ledger with stamps to
 * replay, and only where motion is allowed: under reduced motion, or in a
 * hidden tab, the finished rail already is the end of the replay, and a
 * replay in progress stops where it is rather than finishing unwatched.
 *
 * The clock re-renders only at the plan's boundaries (a step starting or
 * landing), never per frame: nothing on the rail moves between them except
 * the running station's own working indicator.
 */
function useReplay(
  tasks: readonly TaskRow[],
  enabled: boolean,
): {
  available: boolean;
  playing: boolean;
  plan: ReplayPlan | null;
  tasks: readonly TaskRow[];
  start: () => void;
  stop: () => void;
} {
  const motionAllowed = useMotionAllowed();
  const plan = useMemo(() => (enabled ? replayPlan(tasks) : null), [tasks, enabled]);
  const [clock, setClock] = useState<{ origin: number; ms: number } | null>(null);

  useEffect(() => {
    if (!clock || !plan) return;
    if (!motionAllowed) {
      // Hidden, or reduced motion switched on: stop rather than resume later
      // half-way through a replay nobody saw the start of.
      const stop = window.setTimeout(() => {
        setClock(null);
      }, 0);
      return () => {
        window.clearTimeout(stop);
      };
    }
    const next = nextBoundary(plan, clock.ms);
    const elapsed = performance.now() - clock.origin;
    // After the last step lands, hold the finished rail a beat, then hand the
    // page back to the live ledger — which is the same picture, so nothing moves.
    const timer = window.setTimeout(
      () => {
        setClock(next === null ? null : { origin: clock.origin, ms: next });
      },
      next === null ? 400 : Math.max(0, next - elapsed),
    );
    return () => {
      window.clearTimeout(timer);
    };
  }, [clock, plan, motionAllowed]);

  const playing = clock !== null && plan !== null && motionAllowed;
  return {
    available: plan !== null && motionAllowed,
    playing,
    plan,
    tasks: playing ? replayAt(tasks, plan, clock.ms) : tasks,
    start: () => {
      setClock({ origin: performance.now(), ms: 0 });
    },
    stop: () => {
      setClock(null);
    },
  };
}
