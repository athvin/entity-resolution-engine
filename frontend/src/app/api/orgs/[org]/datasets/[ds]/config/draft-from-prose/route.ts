import { NextResponse } from "next/server";
import { z } from "zod";

import { resolveAiConfig } from "@/lib/ai/config";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

const requestSchema = z.object({
  instruction: z.string().trim().min(1).max(2_000),
});

/** er-server's proposal (`POST …/config/draft`, #1717). */
interface ServerProposal {
  drafted: boolean;
  yaml: string | null;
  summary: string;
  model: string;
}

/**
 * Draft a config change from a plain-language description (V7).
 *
 * **Admin, and it never publishes.** The model's output becomes a draft version
 * exactly as the config studio's own editor would create one; publishing stays
 * a separate, deliberate act on a diff a human has read. That is the entire
 * safety model, and it is why this does not need the model to be trustworthy —
 * only useful.
 *
 * **The model call is er-server's** (#1717): `POST …/config/draft` reads the
 * PUBLISHED config — drafting from an unpublished draft would stack edits
 * nobody has approved — asks through `er-ai`, checks the returned document
 * with the workspace's own config loader, and meters the call
 * (`config_author`). This route stores the result as a draft version, and
 * hands over an own-key org's sealed key for the request (`aiKey`).
 *
 * `requireDatasetAccess(org, ds, "admin")` is the authorization, from the SESSION. The
 * `role: "admin"` passed to `forward` only selects which stored key signs the
 * upstream call; it is not a grant. Mixing those two up is how a forwarded
 * identity becomes an impersonation vector, which is the rule D7 established.
 */
export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "admin");
    const parsed = requestSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", "an instruction of 1 to 2000 characters is required");
    }

    const ai = await resolveAiConfig(access, "assistant");
    if (!ai.ok) {
      throw new BffFailure(503, "internal", `rule authoring is unavailable: ${ai.reason}`);
    }

    const proposal = await forward<ServerProposal>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/config/draft`,
      {
        method: "POST",
        role: "admin",
        body: parsed.data,
        aiKey: ai.keySource === "org" ? ai.apiKey : undefined,
      },
    );
    if (!proposal.drafted || proposal.yaml === null) {
      // A 200, not an error: leaving the config unchanged is what the model is
      // ASKED to do when the request is ambiguous or unexpressible, and
      // reporting it as a failure would train people to rephrase until
      // something lands.
      return NextResponse.json({ drafted: false, reason: proposal.summary });
    }

    const created = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/config/versions`,
      {
        method: "POST",
        role: "admin",
        body: { yaml: proposal.yaml },
      },
    );
    return NextResponse.json(
      { drafted: true, summary: proposal.summary, version: created },
      { status: 201 },
    );
  });
}
