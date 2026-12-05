import { NextResponse } from "next/server";
import { z } from "zod";

import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/**
 * A dataset's bindings (#1605): the connections attached to it, as sources in
 * and destinations out. What the Pipeline screen draws. A bare array
 * (`envelopes.json`: `bare`).
 */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const bindings = await forward<unknown[]>(access, `/v1/orgs/${org}/datasets/${ds}/bindings`);
    return NextResponse.json(bindings);
  });
}

/**
 * The two shapes a binding takes. Each is strict and carries only its own
 * direction's fields, as er-server's `BindingIn` does, so a body that mixes a
 * source's fields with a destination's is refused here rather than forwarded.
 * What each value must look like — a runnable cron, a published source that
 * maps columns, an object the extract parser accepts, a path template with
 * `{run_id}` — is er-server's to judge, and its 422 says which.
 */
const createSchema = z.discriminatedUnion("direction", [
  z
    .object({
      direction: z.literal("ingress"),
      connection_id: z.string().trim().min(1),
      source: z.string().trim().min(1),
      cadence: z.string().trim().min(1),
      read: z.record(z.string(), z.union([z.string(), z.boolean()])).optional(),
    })
    .strict(),
  z
    .object({
      direction: z.literal("egress"),
      connection_id: z.string().trim().min(1),
      result_kinds: z.array(z.string().min(1)).min(1),
      format: z.string().min(1),
      trigger: z.string().trim().min(1),
      path_template: z.string().optional(),
    })
    .strict(),
]);

export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "admin");
    const parsed = createSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(
        422,
        "validation",
        "a source needs a connection, a source and a cadence; a destination needs a connection, result kinds, a format and a trigger",
      );
    }
    const created = await forward<unknown>(access, `/v1/orgs/${org}/datasets/${ds}/bindings`, {
      method: "POST",
      role: "admin",
      body: parsed.data,
    });
    return NextResponse.json(created, { status: 201 });
  });
}
