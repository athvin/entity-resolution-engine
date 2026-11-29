"use client";

import { formatKeys } from "@/lib/domain/entity-events";
import { arrivals, departures } from "@/lib/domain/split-preview";
import { ACTIVE_JOB, JobFollow, ReceiptLine, useApplyJob } from "./job-receipt";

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

/**
 * The line under the members list after an unmerge: what was asked for, the
 * job that will do it, and then what actually happened.
 *
 * Nothing is removed when Unmerge is pressed. The split lands when its
 * `apply_corrections` job reconciles, and the receipt follows that job. When
 * it finishes, the entity is read again, and the receipt reports what that
 * read shows rather than what was planned: re-clustering decides where the
 * records go, and the larger fragment keeps the entity's id.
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
        testId="unmerge-receipt-text"
        text={`Unmerge staged: ${rules} wait${request.pairs === 1 ? "s" : ""} for the current run, and the split lands when it finishes.`}
      />
    );
  }
  return (
    <AppliedUnmerge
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

function AppliedUnmerge({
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
  const { job, reread } = useApplyJob(org, ds, entityId, applyJob);
  const state = job?.state;
  const left = departures(request.before, members);
  const split = formatKeys(request.records);
  const leaves = request.records.length === 1 ? "splits" : "split";
  let text: string;
  if (state === undefined || ACTIVE_JOB.has(state)) {
    text = `Unmerge requested: ${rules} written. ${split} ${leaves} off when the apply job finishes.`;
  } else if (state === "succeeded") {
    text = !reread
      ? "The apply job finished. Reading the entity again…"
      : left.length > 0
        ? `Split: ${formatKeys(left)} left this entity.`
        : arrivals(request.before, members).length > 0
          ? "The apply job finished, and this entity changed in another way: see its members."
          : "The apply job finished, and this entity's members did not change.";
  } else {
    const one = request.pairs === 1;
    text = `The apply job ${state}. The never-match rule${one ? " is" : "s are"} recorded, so the next run applies ${one ? "it" : "them"}.`;
  }
  return (
    <div className="flex flex-col gap-2" data-testid="unmerge-receipt">
      <ReceiptLine testId="unmerge-receipt-text" text={text} />
      <JobFollow org={org} ds={ds} job={job} />
    </div>
  );
}
