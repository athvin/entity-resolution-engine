import { NextResponse } from "next/server";

import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/** The outcomes er-server records; anything else is refused here, not passed on. */
const OUTCOMES = new Set(["decided", "left", "abstained"]);

/**
 * What the model said about this dataset's grey band (#1613), newest first.
 *
 * Viewer: reading a decision that was made, and why, spends nothing. The
 * review screen's "Decided by AI" list asks for `outcome=decided`; nothing
 * else is forwarded but the page cursor and size.
 */
export async function GET(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const incoming = new URL(request.url).searchParams;
    const searchParams = new URLSearchParams();
    const outcome = incoming.get("outcome");
    if (outcome !== null) {
      if (!OUTCOMES.has(outcome)) {
        throw new BffFailure(422, "validation", "outcome must be decided | left | abstained");
      }
      searchParams.set("outcome", outcome);
    }
    for (const key of ["cursor", "limit"]) {
      const value = incoming.get(key);
      if (value !== null && value !== "") searchParams.set(key, value);
    }
    const page = await forward<unknown>(access, `/v1/orgs/${org}/datasets/${ds}/ai-adjudications`, {
      searchParams,
    });
    return NextResponse.json(page);
  });
}
