import { NextResponse } from "next/server";

import { BffFailure, datasetPath, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string; ds: string; id: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, id } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    if (!/^[0-9a-f-]{36}$/i.test(id))
      throw new BffFailure(404, "not_found", "Activation not found.");
    return NextResponse.json(
      await forward(access, datasetPath(access, `/source-activations/${id}`)),
    );
  });
}
