import { NextResponse } from "next/server";
import { z } from "zod";

import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/**
 * Survivorship preview (#1616): what a DRAFT config's golden-record rules would
 * do to a sample of real golden records, before anything is published.
 *
 * Steward and up, like the profile's value-bearing fields: the answer carries
 * golden values for sampled entities, which a viewer cannot enumerate any
 * other way. Read-only — the draft is never stored.
 */
const previewSchema = z.object({
  yaml: z
    .string()
    .min(1)
    .max(512 * 1024),
  sample: z.number().int().min(1).max(50).optional(),
  entity_ids: z.array(z.string().min(1).max(128)).max(50).optional(),
});

export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "steward");
    const parsed = previewSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", "a draft yaml body is required");
    }
    const preview = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/survivorship/preview`,
      {
        method: "POST",
        role: "steward",
        body: parsed.data,
      },
    );
    return NextResponse.json(preview);
  });
}
