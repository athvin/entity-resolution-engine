import { NextResponse } from "next/server";

import { forward, requireOrgAccess, respond } from "@/lib/bff/proxy";

/**
 * The org's connected records against its record allowance
 * (`GET /v1/orgs/{org}/usage`, #518, #1522): the total, each dataset's share,
 * the allowance, the soft-buffer limit where deliveries start to be refused,
 * and whether the org is over its allowance or at that limit.
 *
 * Any member may read it, as er-server allows: the person who first meets a
 * refused import is often a steward, and "your allowance is used" should not
 * need an admin to look up. (`/api/orgs/[org]/usage` is the AI meter, a
 * different number from a different store.)
 */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org } = await params;
    const access = await requireOrgAccess(org, "viewer");
    const usage = await forward<unknown>(access, `/v1/orgs/${org}/usage`, { role: "viewer" });
    return NextResponse.json(usage);
  });
}
