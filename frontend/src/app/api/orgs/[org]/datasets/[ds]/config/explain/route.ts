import { NextResponse } from "next/server";
import { z } from "zod";

import { resolveAiConfig } from "@/lib/ai/config";
import { EXPLAINABLE_BLOCKS } from "@/lib/config-ai/blocks";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

const requestSchema = z.object({
  block: z.enum(EXPLAINABLE_BLOCKS),
  rule: z.string().trim().min(1).max(8_000),
});

/** er-server's answer (`POST …/config/explain`, #1717). */
interface ServerExplanation {
  block: string;
  explanation: string | null;
  abstention: string | null;
  model: string;
}

/**
 * Explain one config rule in plain language (V7's second half).
 *
 * **Viewer**, unlike the authoring route: this writes nothing and changes
 * nothing, and the person who most needs a rule explained is usually the one
 * who cannot edit it. Gating it at admin would put the learning curve behind
 * the permission that presumes you have already climbed it.
 *
 * The rule text comes from the client rather than being read server-side, so
 * the studio explains exactly the text the reader is looking at. Today that is
 * the published block (via `extractBlock`); it also means explaining an UNSAVED
 * edit later needs no change here, which is the version someone actually wants
 * when they have just typed something.
 *
 * **The model call is er-server's** (#1717): it holds the prompt, asks through
 * `er-ai`, and meters the call (`config_explain`) in the one meter. This route
 * keeps the session's authorization and hands over an own-key org's sealed key
 * for the request (`aiKey`).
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
      throw new BffFailure(
        422,
        "validation",
        `block must be one of ${EXPLAINABLE_BLOCKS.join(", ")}, with a rule to explain`,
      );
    }

    const ai = await resolveAiConfig(access, "assistant");
    if (!ai.ok) {
      throw new BffFailure(503, "internal", `rule explanation is unavailable: ${ai.reason}`);
    }

    const answer = await forward(access, `/v1/orgs/${org}/datasets/${ds}/config/explain`, {
      method: "POST",
      role: "viewer",
      body: parsed.data,
      aiKey: ai.keySource === "org" ? ai.apiKey : undefined,
    });
    if (answer.explanation === null) {
      // The safety-refusal case lands here too, and reads as "no explanation"
      // rather than as an outage.
      throw new BffFailure(502, "internal", "the model did not return an explanation");
    }
    return NextResponse.json({ block: parsed.data.block, explanation: answer.explanation });
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    config_explanation: [
      `post /v1/orgs/${string}/datasets/${string}/config/explain`,
      ServerExplanation,
    ];
  }
}
