import { NextResponse } from "next/server";
import { z } from "zod";

import { BffFailure, forward, requireOrgAccess, respond } from "@/lib/bff/proxy";

function upstream(org: string, connectionId: string): `/v1/orgs/${string}/connections/${string}` {
  return `/v1/orgs/${org}/connections/${encodeURIComponent(connectionId)}`;
}

/** One connection, with its last test's outcome; never its credential. */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string; connectionId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, connectionId } = await params;
    const access = await requireOrgAccess(org, "viewer");
    const connection = await forward(access, upstream(org, connectionId));
    return NextResponse.json(connection);
  });
}

/**
 * What may change: the label and the directions. A Salesforce connection's
 * URL and secret are fixed at registration — changing them is registering a
 * new one — and er-server refuses a direction a binding still uses (409).
 */
const patchSchema = z
  .object({
    display_name: z.string().optional(),
    directions: z
      .array(z.enum(["ingress", "egress"]))
      .min(1)
      .optional(),
  })
  .strict();

export async function PATCH(
  request: Request,
  { params }: { params: Promise<{ org: string; connectionId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, connectionId } = await params;
    const access = await requireOrgAccess(org, "admin");
    const parsed = patchSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", "a label or a non-empty list of directions");
    }
    const updated = await forward(access, upstream(org, connectionId), {
      method: "PATCH",
      role: "admin",
      body: parsed.data,
    });
    return NextResponse.json(updated);
  });
}

/**
 * Retire a connection. er-server answers 409 while a binding or a schedule
 * uses it, naming each, and that answer is passed through as the reason.
 */
export async function DELETE(
  _request: Request,
  { params }: { params: Promise<{ org: string; connectionId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, connectionId } = await params;
    const access = await requireOrgAccess(org, "admin");
    const result = await forward(access, upstream(org, connectionId), {
      method: "DELETE",
      role: "admin",
    });
    return NextResponse.json(result);
  });
}
