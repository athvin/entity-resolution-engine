import { NextResponse } from "next/server";
import { z } from "zod";

import { resolveAiConfig } from "@/lib/ai/config";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

const requestSchema = z.object({ entity_id: z.string().min(1) });

/** One proposed value for a golden field. */
export interface EnrichSuggestion {
  field: string;
  value: string;
  reason: string;
}

export interface EnrichResponse {
  suggestions: EnrichSuggestion[];
  refused: boolean;
}

/**
 * AI enrichment (design §Phase 2.3): propose fill/normalize values for ONE
 * golden record. This endpoint only SUGGESTS — accepting a value is a separate
 * `mass-update`/`override_field` write the client makes, so the determinism
 * contract and every golden fixture stay untouched. Steward-only: suggestions
 * precede a write, so they sit behind the same role as the write.
 *
 * **The model call is er-server's** (#1718): `POST …/golden-records/{id}/enrich`
 * reads the record, sends the model exactly its enrichable fields, validates
 * the answer back through the field allowlist, and meters the call (`enrich`),
 * refusals included. An own-key org's sealed key is handed over for the
 * request (`aiKey`).
 */
export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "steward");
    // `enrich` rather than `assistant` so a deployment keeps its separate
    // default model for this surface; a tenant-level override applies to both.
    const ai = await resolveAiConfig(access, "enrich");
    if (!ai.ok) {
      throw new BffFailure(503, "internal", `enrichment is unavailable: ${ai.reason}`);
    }
    const parsed = requestSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", "entity_id is required");
    }

    const answer = await forward(
      access,
      `/v1/orgs/${org}/datasets/${ds}/golden-records/${encodeURIComponent(parsed.data.entity_id)}/enrich`,
      {
        method: "POST",
        role: "steward",
        aiKey: ai.keySource === "org" ? ai.apiKey : undefined,
      },
    );
    return NextResponse.json({
      suggestions: answer.suggestions,
      refused: answer.refused,
    } satisfies EnrichResponse);
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    record_enrichment: [
      `post /v1/orgs/${string}/datasets/${string}/golden-records/${string}/enrich`,
      EnrichResponse,
    ];
  }
}
