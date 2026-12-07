import { NextResponse } from "next/server";

import { forward, requireOrgAccess, respond } from "@/lib/bff/proxy";

/**
 * Test a connection: er-server reaches it the way a pull or a delivery would
 * (assumes the S3 role and lists the prefix; exchanges Salesforce's client
 * credentials for a token) and records the outcome on the connection. The
 * answer is a sentence of statuses and error classes, never a credential.
 *
 * Admin, like the other writes: a test records its outcome on the row and
 * spends a call against the customer's account.
 */
export async function POST(
  _request: Request,
  { params }: { params: Promise<{ org: string; connectionId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, connectionId } = await params;
    const access = await requireOrgAccess(org, "admin");
    const tested = await forward<unknown>(
      access,
      `/v1/orgs/${org}/connections/${encodeURIComponent(connectionId)}/test`,
      { method: "POST", role: "admin" },
    );
    return NextResponse.json(tested);
  });
}
