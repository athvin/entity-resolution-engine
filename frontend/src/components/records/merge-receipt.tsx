"use client";

import { formatKeys } from "@/lib/domain/entity-events";
import { arrivals } from "@/lib/domain/split-preview";
import { ACTIVE_JOB, JobFollow, ReceiptLine, useApplyJob } from "./job-receipt";

/** A merge as the server took it: an always-match rule handed to an apply job. */
export interface MergeRequest {
  applyJob: string | null;
  /** The entity being merged into this one. */
  target: { id: string; name: string };
  /** This entity's member keys when the merge was asked for. */
  before: string[];
}

/**
 * The line under the members list after "Merge with…": the design doc's own
 * example of motion ("a merged pair visually collapsing into one entity"),
 * told at the moment it is true.
 *
 * Nothing folds when the merge is confirmed. The always-match rule is a staged
 * action, and the entities become one when its apply job reconciles. The
 * receipt follows that job. When the job finishes, the entity is read again,
 * and the records that arrived rise into the members list as the receipt names
 * them. The arrivals come from that read, not from what was asked for.
 */
export function MergeReceipt({
  org,
  ds,
  entityId,
  request,
  members,
}: {
  org: string;
  ds: string;
  entityId: string;
  request: MergeRequest;
  /** The entity's member keys now. */
  members: readonly string[];
}) {
  if (request.applyJob === null) {
    return (
      <ReceiptLine
        testId="merge-receipt-text"
        text={`Merge staged: an always-match rule with ${request.target.name} waits for the next run.`}
      />
    );
  }
  return (
    <AppliedMerge
      org={org}
      ds={ds}
      entityId={entityId}
      request={request}
      applyJob={request.applyJob}
      members={members}
    />
  );
}

function AppliedMerge({
  org,
  ds,
  entityId,
  request,
  applyJob,
  members,
}: {
  org: string;
  ds: string;
  entityId: string;
  request: MergeRequest;
  applyJob: string;
  members: readonly string[];
}) {
  const { job, reread } = useApplyJob(org, ds, entityId, applyJob);
  const state = job?.state;
  const joined = arrivals(request.before, members);
  let text: string;
  if (state === undefined || ACTIVE_JOB.has(state)) {
    text = `Merge requested: an always-match rule with ${request.target.name} written. Its records join this entity when the apply job finishes.`;
  } else if (state === "succeeded") {
    text = !reread
      ? "The apply job finished. Reading the entity again…"
      : joined.length > 0
        ? `Merged: ${formatKeys(joined)} joined this entity.`
        : "The apply job finished, and this entity's members did not change.";
  } else {
    text = `The apply job ${state}. The always-match rule is recorded, so the next run applies it.`;
  }
  return (
    <div className="flex flex-col gap-2" data-testid="merge-receipt">
      <ReceiptLine testId="merge-receipt-text" text={text} />
      <JobFollow org={org} ds={ds} job={job} />
    </div>
  );
}
