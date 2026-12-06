import { NextResponse } from "next/server";

import { forward, requireOrgAccess, respond } from "@/lib/bff/proxy";

/**
 * Who an S3 connection's role must trust (#1662): this deployment's AWS
 * account, narrowed to its own roles. The Connections page builds the trust
 * policy from it and the connection's external ID.
 *
 * A viewer read, like the list it sits beside: it names no tenant's data,
 * only the deployment's own principal. A deployment that cannot assume a
 * customer's role answers 503, and that reaches the page as said, rather
 * than as a principal nothing will ever call from.
 */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org } = await params;
    const access = await requireOrgAccess(org, "viewer");
    const principal = await forward<unknown>(access, `/v1/orgs/${org}/connections/aws-principal`);
    return NextResponse.json(principal);
  });
}
