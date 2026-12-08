import { NextResponse } from "next/server";
import { z } from "zod";

import type { components } from "@/lib/api/schema";
import { BffFailure, datasetPath, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

const requestSchema = z.object({ columns: z.array(z.string()) }).strict();

/** Request editable defaults using only the selected file's column names. */
export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "steward");
    const parsed = requestSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success)
      throw new BffFailure(422, "validation", "send only the source column names");
    const proposal = await forward<components["schemas"]["SourceMappingProposal"]>(
      access,
      datasetPath(access, "/source-mapping"),
      { method: "POST", role: "steward", body: parsed.data },
    );
    return NextResponse.json(proposal);
  });
}
