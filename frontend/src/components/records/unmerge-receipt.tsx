"use client";

import { useEffect } from "react";
import Link from "next/link";
import { useQueryClient } from "@tanstack/react-query";

import { JobRail } from "@/components/runs/pipeline-rail";
import { formatKeys } from "@/lib/domain/entity-events";
import { departures } from "@/lib/domain/split-preview";
import { useJob } from "@/lib/query/hooks";
import { queryKeys } from "@/lib/query/keys";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

/** What the steward asked for, as the server answered it. */
export interface UnmergeRequest {
  status: "applied" | "staged";
  /** Never-rules written: one per record split off. */
  pairs: number;
  applyJob: string | null;
  /** The record keys split off. */
  records: string[];
  /** The entity's member keys when Unmerge was pressed. */
  before: string[];
}

const ACTIVE = new Set(["queued", "dispatching", "running", "retrying", "canceling"]);

/**
 * The line under the members list after an unmerge: what was asked for, the
 * job that will do it, and then what actually happened.
 *
 * Nothing is removed when Unmerge is pressed. The split is a lake change, so
 * it lands when its `apply_corrections` job reconciles (design §4), and the
 * page says so, following the job on its compact rail. When the job is seen to
 * finish, the entity is read again, and the receipt reports what that read
 * shows rather than what was planned: re-clustering decides where the records
 * go, and the larger fragment keeps the entity's id.
 */
export function UnmergeReceipt({
  org,
  ds,
  entityId,
  request,
  members,
}: {
  org: string;
  ds: string;
  entityId: string;
  request: UnmergeRequest;
  /** The entity's member keys now. */
  members: readonly string[];
}) {
  const rules = `${String(request.pairs)} never-match rule${request.pairs === 1 ? "" : "s"}`;
  if (request.status === "staged" || request.applyJob === null) {
    return (
      <ReceiptLine
        text={`Unmerge staged: ${rules} wait${request.pairs === 1 ? "s" : ""} for the current run, and the split lands when it finishes.`}
      />
    );
  }
  return (
    <AppliedReceipt
      org={org}
      ds={ds}
      entityId={entityId}
      request={request}
      applyJob={request.applyJob}
      rules={rules}
      members={members}
    />
  );
}

function AppliedReceipt({
  org,
  ds,
  entityId,
  request,
  applyJob,
  rules,
  members,
}: {
  org: string;
  ds: string;
  entityId: string;
  request: UnmergeRequest;
  applyJob: string;
  rules: string;
  members: readonly string[];
}) {
  const job = useJob(org, ds, applyJob);
  const state = job.data?.state;
  const queryClient = useQueryClient();
  // The job finishing is when the entity changes, so read it again then. The
  // read, not the plan, decides what the receipt says next.
  useEffect(() => {
    if (state === "succeeded") {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
    }
  }, [state, queryClient, org, ds, entityId]);

  const left = departures(request.before, members);
  const split = formatKeys(request.records);
  const leaves = request.records.length === 1 ? "splits" : "split";
  let text: string;
  if (state === undefined || ACTIVE.has(state)) {
    text = `Unmerge requested: ${rules} written. ${split} ${leaves} off when the apply job finishes.`;
  } else if (state === "succeeded") {
    text =
      left.length > 0
        ? `Split: ${formatKeys(left)} left this entity.`
        : "The apply job finished. Reading the entity again…";
  } else {
    const one = request.pairs === 1;
    text = `The apply job ${state}. The never-match rule${one ? " is" : "s are"} recorded, so the next run applies ${one ? "it" : "them"}.`;
  }

  return (
    <div className="flex flex-col gap-2" data-testid="unmerge-receipt">
      <ReceiptLine text={text} />
      {job.data && ACTIVE.has(job.data.state) && (
        <span className="flex items-center gap-3">
          <JobRail org={org} ds={ds} job={job.data} />
          <Link
            href={`/${org}/${ds}/runs/${applyJob}`}
            className="text-muted-foreground shrink-0 text-xs hover:underline"
            data-testid="unmerge-receipt-job"
          >
            watch →
          </Link>
        </span>
      )}
    </div>
  );
}

/** One sentence that rises in each time it changes while watched (muted text moves; it never fades). */
function ReceiptLine({ text }: { text: string }) {
  const seen = useObservedChange(text);
  return (
    <p className="text-muted-foreground text-sm" role="status">
      <span
        key={seen}
        className={cn("inline-block", seen > 0 && "animate-rise-in")}
        data-testid="unmerge-receipt-text"
      >
        {text}
      </span>
    </p>
  );
}
