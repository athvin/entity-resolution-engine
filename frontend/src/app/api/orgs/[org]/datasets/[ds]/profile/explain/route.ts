import { NextResponse } from "next/server";
import { z } from "zod";

import { resolveAiConfig } from "@/lib/ai/config";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

const requestSchema = z.object({
  subject: z.enum(["raw", "standardized", "golden"]),
  source: z.string().min(1).optional(),
  tier: z.union([z.literal(1), z.literal(2)]),
});

/** er-server's narrative (`POST …/profile/explain`, #1718). */
interface ServerNarrative {
  summary: string | null;
  blocking: string[];
  abstention: string | null;
  model: string;
}

/**
 * A plain-language briefing over a profile, opt-in (§8).
 *
 * **Deterministic first, prose second.** The findings registry has already
 * decided what is wrong and said it in sentences that carry their own numbers;
 * this explains what they mean *together*, which is the one thing a registry
 * cannot do. It is a request, never automatic — nobody should pay a model call
 * for a page view.
 *
 * **The profile is read upstream, never accepted from the client.** If the
 * payload arrived from the browser, a caller could put real values in it and
 * have them forwarded to a third-party model under the feature's own name.
 * er-server reads the stored profile with values redacted and reduces it to an
 * allowlist of statistics before the model sees anything (#1718); this route
 * sends only which profile to narrate.
 *
 * **Viewer**, like `config/explain`: this writes nothing, and the narrative is
 * built from statistics the viewer can already see. The model call is
 * er-server's, metered there (`profile_narrative`); an own-key org's sealed key
 * is handed over for the request (`aiKey`).
 */
export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const parsed = requestSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", "subject and tier are required");
    }

    const ai = await resolveAiConfig(access, "assistant");
    if (!ai.ok) {
      throw new BffFailure(503, "internal", `the profile narrative is unavailable: ${ai.reason}`);
    }

    const narrative = await forward(access, `/v1/orgs/${org}/datasets/${ds}/profile/explain`, {
      method: "POST",
      role: "viewer",
      body: parsed.data,
      aiKey: ai.keySource === "org" ? ai.apiKey : undefined,
    });
    if (narrative.summary === null) {
      // The safety-refusal case lands here too, and reads as "no narrative"
      // rather than as an outage.
      throw new BffFailure(502, "internal", "the model did not return a narrative");
    }
    return NextResponse.json({ summary: narrative.summary, blocking: narrative.blocking });
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    profile_narrative: [
      `post /v1/orgs/${string}/datasets/${string}/profile/explain`,
      ServerNarrative,
    ];
  }
}
