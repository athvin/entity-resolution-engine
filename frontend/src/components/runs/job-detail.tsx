"use client";

import { RunMorph } from "@/components/runs/run-morph";
import { useEffect } from "react";
import Link from "next/link";
import { useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, CheckCircle2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import {
  effectiveRole,
  useJob,
  useJobAction,
  useJobTasks,
  useRuns,
  useSession,
} from "@/lib/query/hooks";
import { queryKeys } from "@/lib/query/keys";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";
import { isLiveTry } from "@/lib/domain/pipeline";
import { entityChangeLine } from "@/lib/domain/run-steps";
import { RunSteps } from "./run-steps";
import { RunChanges } from "./run-changes";
import { TrainingCard } from "./training-card";
import { StateChip } from "./runs-content";
import { TaskList } from "./task-list";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { jobKindLabel } from "@/lib/domain/run-kinds";

const ACTIVE = new Set(["queued", "dispatching", "running", "retrying", "canceling"]);
const ROLE_RANK = { viewer: 0, steward: 1, admin: 2 } as const;

/** Job kinds whose run reconciles, and so writes entity events to read back. */
const RECONCILING_KINDS = new Set([
  "run_all_full",
  "run_all_incremental",
  "correct",
  "apply_corrections",
]);

/** Job kinds whose success means the corpus re-resolved — duplicates are fresh. */
const RESOLVING_KINDS = new Set(["run_all_full", "run_all_incremental"]);

export function JobDetail({ org, jobId }: { org: string; jobId: string }) {
  const ds = useDatasetSlug();
  const job = useJob(org, ds, jobId);
  const session = useSession();
  const cancel = useJobAction(org, ds, jobId, "cancel");
  const resume = useJobAction(org, ds, jobId, "resume");
  const jobActive = job.data ? ACTIVE.has(job.data.state) : false;
  const tasks = useJobTasks(org, ds, jobId, jobActive);
  const runs = useRuns(org, ds);
  const queryClient = useQueryClient();
  // The run finishing while the page is watched: `undefined` while loading, so
  // opening a run that has already succeeded is not "seeing it finish".
  const finishSeen = useObservedChange(job.data ? job.data.state === "succeeded" : undefined);
  useEffect(() => {
    // Its run row, which carries the outcome, lands with the next runs read;
    // ask for it now rather than on the 30s poll.
    if (finishSeen > 0) void queryClient.invalidateQueries({ queryKey: queryKeys.runs(org, ds) });
  }, [finishSeen, queryClient, org, ds]);

  if (job.isPending || !job.data) {
    return (
      <div className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4">
        <Skeleton className="h-8 w-56" />
        <Skeleton className="h-48 w-full" />
      </div>
    );
  }
  const data = job.data;
  const run = runs.data?.find((row) => row.id === (data as { run_id?: string | null }).run_id);
  const role = effectiveRole(session.data, org);
  const runId = (data as { run_id?: string | null }).run_id ?? null;
  const ledger = tasks.data ?? [];
  const live = (taskId: string) =>
    ledger.find((task) => task.task_id === taskId && isLiveTry(task));
  const trainTask = live("train");
  const training = trainTask?.state === "succeeded" ? trainTask.facts?.training : undefined;
  const finishTask = live("finish");
  const changes =
    finishTask?.state === "succeeded" && finishTask.facts?.entityChanges
      ? entityChangeLine(finishTask.facts.entityChanges)
      : null;
  const isSteward = role !== null && ROLE_RANK[role] >= ROLE_RANK.steward;

  return (
    <div
      className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="job-detail"
    >
      <div>
        <Link
          href={`/${org}/${ds}/runs`}
          className="text-muted-foreground mb-2 inline-flex items-center gap-1 text-sm hover:underline"
        >
          <ArrowLeft className="size-3.5" /> Runs
        </Link>
        {/* Where a "watch" link opens into (#1351). */}
        <RunMorph jobId={jobId} page>
          <div
            className="flex flex-wrap items-center gap-3"
            data-testid="job-header"
            data-tour="run-status"
          >
            <h1 className="text-xl font-semibold lg:text-2xl" title={data.kind}>
              {jobKindLabel(data.kind)}
            </h1>
            <StateChip state={data.state} />
            <span className="text-muted-foreground font-mono text-xs">{jobId}</span>
            {(data as { created_by?: string | null }).created_by && (
              <span className="text-muted-foreground text-xs" data-testid="job-attribution">
                by{" "}
                {(data as { schedule_id?: string | null }).schedule_id
                  ? "schedule"
                  : ((data as { created_by?: string }).created_by ?? "")
                      .replace(/^user:/, "")
                      .replace(/ via key:.*$/, "")}
              </span>
            )}
            <span className="flex-1" />
            {isSteward && ACTIVE.has(data.state) && data.state !== "canceling" && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  cancel.mutate();
                }}
                disabled={cancel.isPending}
                data-testid="job-cancel"
              >
                Cancel
              </Button>
            )}
            {isSteward && (data.state === "failed" || data.state === "canceled") && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  resume.mutate();
                }}
                disabled={resume.isPending}
                data-testid="job-resume"
              >
                Resume
              </Button>
            )}
          </div>
        </RunMorph>
      </div>

      <RunSteps
        tasks={ledger}
        pending={tasks.isPending}
        jobState={data.state}
        jobActive={jobActive}
        autoMergedPairs={run?.auto_merged_pairs}
      />

      {training && <TrainingCard training={training} org={org} ds={ds} />}

      {data.state === "succeeded" && RECONCILING_KINDS.has(data.kind) && runId !== null && (
        <RunChanges
          org={org}
          ds={ds}
          runId={runId}
          counts={finishTask?.state === "succeeded" ? finishTask.facts?.entityChanges : undefined}
        />
      )}

      {/* The ledger itself, try by try, with the steward's retry: the rail
       * above is the same rows read as a line. */}
      <TaskList
        org={org}
        ds={ds}
        jobId={jobId}
        canRetry={isSteward}
        jobActive={ACTIVE.has(data.state)}
        jobState={data.state}
      />

      {data.state === "succeeded" && RESOLVING_KINDS.has(data.kind) && (
        /* The one flourish on this surface, and only for the reader who saw
         * the run finish: a run finishing is the thing they were waiting on,
         * often for minutes. Opening a run that finished earlier shows the
         * same card at rest (motion.md, "Seen while watching"). */
        <Card
          className={cn("border-foreground/40", finishSeen > 0 && "animate-scale-in")}
          data-testid="job-success"
          data-watched={finishSeen > 0 ? "true" : undefined}
        >
          <CardContent className="flex flex-wrap items-center gap-3 p-4 text-sm lg:p-6">
            <CheckCircle2 className="text-foreground size-5" />
            <span className="font-medium">
              Run complete
              {typeof run?.auto_merged_pairs === "number" &&
                ` — ${run.auto_merged_pairs.toLocaleString()} pair${run.auto_merged_pairs === 1 ? "" : "s"} merged automatically`}
              .
              {changes && (
                <span
                  className="text-muted-foreground block text-xs font-normal tabular-nums"
                  data-testid="job-success-changes"
                >
                  Entities: {changes}
                </span>
              )}
            </span>
            <span className="flex-1" />
            <Button asChild size="sm" variant="outline" data-testid="job-success-reviews">
              <Link href={`/${org}/${ds}/reviews`}>Review close calls</Link>
            </Button>
            <Button asChild size="sm" data-testid="job-success-cta">
              <Link href={`/${org}/${ds}/duplicates`}>View duplicate groups</Link>
            </Button>
          </CardContent>
        </Card>
      )}

      {data.error_class && (
        <Card data-testid="job-error">
          <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
            <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
              Failure
            </CardTitle>
          </CardHeader>
          <CardContent className="p-4 pt-2 text-sm lg:p-6 lg:pt-2">
            <p className="font-medium">{data.error_class}</p>
            <p className="text-muted-foreground mt-1 text-xs whitespace-pre-wrap">
              {(data as { error_detail?: string | null }).error_detail ?? ""}
            </p>
            <p className="text-muted-foreground mt-2 text-xs">
              Attempt {data.attempt} of {(data as { max_attempts?: number }).max_attempts ?? "?"}
              {data.error_class === "transient_io" && " — transient failures retry automatically."}
            </p>
          </CardContent>
        </Card>
      )}
    </div>
  );
}
