import { NextResponse } from "next/server";
import { z } from "zod";

import { resolveAiConfig } from "@/lib/ai/config";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

const unit = z.number().min(0).max(1).nullable().optional();

/**
 * The request shape.
 *
 * Note what is NOT accepted: there is no field for a cell value. A sample is
 * rates, lengths and SHAPES, and er-server re-shapes the shapes before any of
 * it reaches a model, so a value cannot be smuggled through even deliberately.
 */
const requestSchema = z.union([
  z.object({ source: z.string().min(1).max(200) }).strict(),
  z
    .object({
      sample: z
        .object({
          row_count: z.number().int().min(0).max(100_000_000),
          columns: z
            .array(
              z
                .object({
                  name: z.string().min(1).max(200),
                  fill_rate: z.number().min(0).max(1),
                  distinct_ratio: unit,
                  shapes: z.array(z.string().max(40)).max(4).default([]),
                  parses_as_integer: unit,
                  parses_as_number: unit,
                  parses_as_date: unit,
                  parses_as_timestamp: unit,
                  length_avg: z.number().min(0).nullable().optional(),
                  length_max: z.number().int().min(0).nullable().optional(),
                  padded_share: unit,
                })
                .strict(),
            )
            .min(1)
            .max(80),
        })
        .strict(),
    })
    .strict(),
]);

/**
 * Analyse a source: its record key, change time, mapping, grain fit and
 * cleanup, proposed and never applied (#1614).
 *
 * er-server does the analysis — the statistics' proposal always, the model's
 * reading when the org's AI switch is on — so the call to the model is metered
 * and attributed where every other AI call is. This route's own job is the one
 * thing er-server cannot do: an org that brought its own model key has it
 * sealed HERE, and it is handed over for this one request (`aiKey`). An org on
 * the deployment's key sends nothing extra; er-server uses its own.
 *
 * Steward+, matching the wizard: mapping a source precedes creating one.
 */
export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "steward");
    const parsed = requestSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(
        422,
        "validation",
        "send a delivered `source` by name, or a `sample` of column statistics",
      );
    }
    const ai = await resolveAiConfig(access, "enrich");
    const aiKey = ai.ok && ai.keySource === "org" ? ai.apiKey : undefined;
    const analysis = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/source-analysis`,
      { method: "POST", role: "steward", body: parsed.data, aiKey },
    );
    return NextResponse.json(analysis);
  });
}
