import { NextResponse } from "next/server";

import { narrowLedger } from "@/lib/domain/task-facts";
import { forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/**
 * Every try of every task of one job, live and archived
 * (batch-orchestration-design §4.2's task list).
 *
 * Viewer-readable: seeing which stage a run is on, which try it is, and what
 * each finished stage reported (how many deliveries it took in, what it
 * changed) is reading the run's own progress — the same thing the job row
 * already shows, at the resolution the ledger records it.
 *
 * **Narrowed, never passed through.** The upstream row also carries the work
 * order (`input`), every task's raw `output` — which for `apply_corrections`
 * holds staged steward payloads and golden records — and pod, node and image
 * identity. `narrowLedger` keeps the columns the run page draws and an
 * allowlist of named, type-checked facts, so none of that reaches a viewer's
 * browser (`lib/domain/task-facts.ts`).
 */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string; ds: string; jobId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, jobId } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const result = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/jobs/${encodeURIComponent(jobId)}/tasks`,
      { role: "viewer" },
    );
    return NextResponse.json(narrowLedger(result));
  });
}
