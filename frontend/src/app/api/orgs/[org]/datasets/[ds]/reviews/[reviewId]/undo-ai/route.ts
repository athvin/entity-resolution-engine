import { NextResponse } from "next/server";

import { forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/**
 * Undo a decision the model made on this review (#1613).
 *
 * Steward, the role every resolve needs: undoing a decision is resolving the
 * pair back to a question. er-server retracts the assertion the decision
 * wrote, reopens the review, applies both and records who undid it — there is
 * no body, because there is nothing to choose.
 */
export async function POST(
  _request: Request,
  { params }: { params: Promise<{ org: string; ds: string; reviewId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, reviewId } = await params;
    const access = await requireDatasetAccess(org, ds, "steward");
    const result = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/reviews/${encodeURIComponent(reviewId)}/undo-ai`,
      { method: "POST", role: "steward" },
    );
    return NextResponse.json(result);
  });
}
