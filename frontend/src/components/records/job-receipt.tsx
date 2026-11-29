"use client";

import { useEffect, useState } from "react";
import Link from "next/link";
import { useQueryClient } from "@tanstack/react-query";

import { JobRail } from "@/components/runs/pipeline-rail";
import { RUN_OPEN_TYPES, RunMorph } from "@/components/runs/run-morph";
import { useJob, type JobRow } from "@/lib/query/hooks";
import { queryKeys } from "@/lib/query/keys";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

/**
 * The parts every steward receipt shares, for a write that is really a job.
 *
 * A split, a merge and a written rule are all lake changes (design §4): the
 * server stages the actions and hands them to an `apply_corrections` job, and
 * the entity changes when that job reconciles. So the receipt follows the job,
 * and when it is seen to finish, reads the entity again. What the receipt says
 * next is up to that read, not the plan.
 */

export const ACTIVE_JOB = new Set(["queued", "dispatching", "running", "retrying", "canceling"]);

/**
 * Follow an apply job; when it succeeds, read the entity again.
 *
 * `reread` says whether that read has landed. Between the job finishing and
 * the read arriving, the entity on screen is still the one from before, and a
 * receipt that compared it then would report "nothing changed" for a moment
 * before correcting itself.
 */
export function useApplyJob(
  org: string,
  ds: string,
  entityId: string,
  applyJob: string,
): { job: JobRow | undefined; reread: boolean } {
  const job = useJob(org, ds, applyJob);
  const state = job.data?.state;
  const queryClient = useQueryClient();
  const entityKey = queryKeys.entity(org, ds, entityId);
  const [succeededAt, setSucceededAt] = useState<number | null>(null);
  useEffect(() => {
    if (state === "succeeded") {
      setSucceededAt(Date.now());
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
    }
  }, [state, queryClient, org, ds, entityId]);
  const updatedAt = queryClient.getQueryState(entityKey)?.dataUpdatedAt ?? 0;
  return { job: job.data, reread: succeededAt !== null && updatedAt >= succeededAt };
}

/** The job on its compact rail, with the way to watch it, while it can move. */
export function JobFollow({ org, ds, job }: { org: string; ds: string; job: JobRow | undefined }) {
  if (!job || !ACTIVE_JOB.has(job.state)) return null;
  return (
    // "watch" opens the rail into the run page's header (#1351).
    <RunMorph jobId={job.id}>
      <span className="flex items-center gap-3">
        <JobRail org={org} ds={ds} job={job} />
        <Link
          href={`/${org}/${ds}/runs/${job.id}`}
          transitionTypes={RUN_OPEN_TYPES}
          className="text-muted-foreground shrink-0 text-xs hover:underline"
          data-testid="receipt-job"
        >
          watch →
        </Link>
      </span>
    </RunMorph>
  );
}

/** One sentence that rises in each time it changes while watched (muted text moves; it never fades). */
export function ReceiptLine({ text, testId }: { text: string; testId: string }) {
  const seen = useObservedChange(text);
  return (
    <p className="text-muted-foreground text-sm" role="status">
      <span
        key={seen}
        className={cn("inline-block", seen > 0 && "animate-rise-in")}
        data-testid={testId}
      >
        {text}
      </span>
    </p>
  );
}
