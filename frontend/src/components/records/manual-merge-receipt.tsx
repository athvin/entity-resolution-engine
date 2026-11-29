"use client";

import Link from "next/link";

import { useJob } from "@/lib/query/hooks";
import { ACTIVE_JOB, JobFollow, ReceiptLine } from "./job-receipt";

/** A manual merge as the server took it. */
export interface ManualMergeRequest {
  /** The apply job the merge was handed to; `null` when it was only staged. */
  applyJob: string | null;
  /** The entity the others merge into. */
  survivor: { id: string; name: string };
}

/**
 * The line on the records list after a manual merge: the request, the job
 * that applies it, and then the survivor to open.
 *
 * The merge is staged actions handed to an `apply_corrections` job (`apply_now`),
 * so the list does not change when it is confirmed. The line follows that job
 * and, once it has succeeded, points at the entity the records now share.
 */
export function ManualMergeReceipt({
  org,
  ds,
  request,
}: {
  org: string;
  ds: string;
  request: ManualMergeRequest;
}) {
  if (request.applyJob === null) {
    return (
      <ReceiptLine
        testId="manual-merge-done"
        text={`Merge staged: it applies to ${request.survivor.name} with the next run.`}
      />
    );
  }
  return <AppliedManualMerge org={org} ds={ds} request={request} applyJob={request.applyJob} />;
}

function AppliedManualMerge({
  org,
  ds,
  request,
  applyJob,
}: {
  org: string;
  ds: string;
  request: ManualMergeRequest;
  applyJob: string;
}) {
  const job = useJob(org, ds, applyJob).data;
  const state = job?.state;
  const text =
    state === undefined || ACTIVE_JOB.has(state)
      ? `Merge requested: the apply job is merging them into ${request.survivor.name}.`
      : state === "succeeded"
        ? `Merged into ${request.survivor.name}.`
        : `The apply job ${state}. The merge is recorded, so the next run applies it.`;
  return (
    <div className="flex flex-col gap-2">
      <span className="flex flex-wrap items-baseline gap-x-3">
        <ReceiptLine testId="manual-merge-done" text={text} />
        {state === "succeeded" && (
          <Link
            href={`/${org}/${ds}/records/${request.survivor.id}`}
            className="text-sm underline underline-offset-2"
            data-testid="manual-merge-open"
          >
            Open it →
          </Link>
        )}
      </span>
      <JobFollow org={org} ds={ds} job={job} />
    </div>
  );
}
