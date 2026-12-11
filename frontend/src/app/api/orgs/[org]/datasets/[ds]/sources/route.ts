import { NextResponse } from "next/server";

import { datasetPath, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/** The configured sources and available priority rank from the published Rust config. */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    return NextResponse.json(await forward(access, datasetPath(access, "/sources")));
  });
}
