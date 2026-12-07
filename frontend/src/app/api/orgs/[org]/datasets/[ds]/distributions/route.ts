import { NextResponse } from "next/server";

import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/**
 * The shape of the resolved corpus (#1523): every stored pair's score in a
 * hundred 0.01-wide buckets, and how many entities hold each number of
 * records. Viewer-level, like the metrics it sits beside.
 *
 * `?snapshot=N` reads a run's results after a newer run. Validated here, as
 * the golden-record route does, so a non-numeric value is a 422 rather than a
 * lake type error that reads like an outage.
 */
export async function GET(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");

    const searchParams = new URLSearchParams();
    const raw = new URL(request.url).searchParams.get("snapshot");
    if (raw !== null) {
      const snapshot = Number(raw);
      if (!Number.isInteger(snapshot) || snapshot < 0) {
        throw new BffFailure(422, "validation", "snapshot must be a non-negative integer");
      }
      searchParams.set("snapshot", String(snapshot));
    }

    const body = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/distributions`,
      searchParams.size > 0 ? { searchParams } : {},
    );
    return NextResponse.json(body);
  });
}
