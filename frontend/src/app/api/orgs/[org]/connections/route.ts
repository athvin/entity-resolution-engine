import { NextResponse } from "next/server";

import { forward, requireOrgAccess, respond } from "@/lib/bff/proxy";

/**
 * The org's active Salesforce connections, without credentials — what the
 * Schedules screen's pull picker lists (#1610).
 *
 * Read-only on purpose. Registering a connection sends a client secret, and
 * that surface (a Connections page, #1608) is its own piece of work; until it
 * ships, connections are registered through the public API.
 *
 * Org-level rather than dataset-level because a connection is an org fact:
 * one Salesforce org can feed several datasets. `salesforce_connections_index`
 * answers a bare array (`envelopes.json`: `bare`).
 */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org } = await params;
    const access = await requireOrgAccess(org, "viewer");
    const connections = await forward<unknown[]>(access, `/v1/orgs/${org}/connections`);
    return NextResponse.json(connections);
  });
}
