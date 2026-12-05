import { NextResponse } from "next/server";
import { z } from "zod";

import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/**
 * Transform preview (#1615): a DRAFT config's cleanup rules run over a sample
 * of one source's real raw values, rule by rule, before anything is published.
 *
 * Steward and up: the answer is raw delivered values, which a viewer cannot
 * read anywhere else. Read-only — the draft is never stored.
 */
const previewSchema = z.object({
  yaml: z
    .string()
    .min(1)
    .max(512 * 1024),
  source: z.string().min(1).max(128),
  attribute: z.string().min(1).max(64),
  sample: z.number().int().min(1).max(100).optional(),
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
      throw new BffFailure(
        422,
        "validation",
        "a draft yaml, a source and an attribute are required",
      );
    }
    const preview = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/transforms/preview`,
      { method: "POST", role: "steward", body: parsed.data },
    );
    return NextResponse.json(preview);
  });
}
