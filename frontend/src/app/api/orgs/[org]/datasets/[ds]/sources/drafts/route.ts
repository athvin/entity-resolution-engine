import { NextResponse } from "next/server";

import { datasetPath, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/** Save the edited source against the version the administrator reviewed. */
export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "admin");
    const result = await forward(access, datasetPath(access, "/source-drafts"), {
      method: "POST",
      role: "admin",
      body: await request.json().catch(() => null),
    });
    return NextResponse.json(result);
  });
}
