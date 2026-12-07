import { NextResponse } from "next/server";
import { z } from "zod";

import { resolveAiConfig } from "@/lib/ai/config";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/** A draft to improve on — the one open in the editor — or nothing for the
 * active config. */
const suggestSchema = z
  .object({
    yaml: z
      .string()
      .min(1)
      .max(512 * 1024)
      .optional(),
  })
  .strict();

/**
 * Suggest survivorship (#1617): a rule chain per golden attribute and a source
 * trust order, from each source's field statistics — computed on er-server,
 * where the model call is made and metered. Nothing is applied: the editor
 * accepts each part into its draft, and the preview beside it shows what that
 * does to golden records.
 *
 * Steward and up, like the preview. An org that brought its own model key has
 * it sealed here, and it is handed over for this one request (`aiKey`).
 */
export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "steward");
    const parsed = suggestSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", "send an optional draft `yaml`, and nothing else");
    }
    const ai = await resolveAiConfig(access, "enrich");
    const aiKey = ai.ok && ai.keySource === "org" ? ai.apiKey : undefined;
    const suggestion = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/survivorship/suggest`,
      { method: "POST", role: "steward", body: parsed.data, aiKey },
    );
    return NextResponse.json(suggestion);
  });
}
