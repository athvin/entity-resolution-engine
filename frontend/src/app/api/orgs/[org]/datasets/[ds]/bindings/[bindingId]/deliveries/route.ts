import { NextResponse } from "next/server";
import { z } from "zod";

import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

function upstream(
  org: string,
  ds: string,
  bindingId: string,
): `/v1/orgs/${string}/datasets/${string}/bindings/${string}/deliveries` {
  return `/v1/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}/deliveries`;
}

/**
 * A destination's delivery journal (#1607), newest first: one row per result
 * kind per run — where it went, its manifest, rows and checksum once sent,
 * and why it failed when it did. A bare array (`envelopes.json`: `bare`).
 * er-server clamps `limit`; a source binding is its 422.
 */
export async function GET(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string; bindingId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, bindingId } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const searchParams = new URLSearchParams();
    const limit = new URL(request.url).searchParams.get("limit");
    if (limit !== null) searchParams.set("limit", limit);
    const rows = await forward(access, upstream(org, ds, bindingId), { searchParams });
    return NextResponse.json(rows);
  });
}

/**
 * Deliver now, or retry: `{}` delivers the dataset's latest succeeded run,
 * `{"run_id"}` that run. Kinds already sent are never written again, so this
 * one route is both. Strict, as er-server's `DeliverIn` is.
 */
const deliverSchema = z.object({ run_id: z.string().trim().min(1).optional() }).strict();

export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string; bindingId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, bindingId } = await params;
    const access = await requireDatasetAccess(org, ds, "steward");
    const parsed = deliverSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(
        422,
        "validation",
        "a delivery takes nothing, or the run_id of a succeeded run",
      );
    }
    const queued = await forward(access, upstream(org, ds, bindingId), {
      method: "POST",
      role: "steward",
      body: parsed.data,
    });
    return NextResponse.json(queued, { status: 202 });
  });
}
