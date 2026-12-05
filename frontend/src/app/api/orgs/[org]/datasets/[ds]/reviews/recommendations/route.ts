import { NextResponse } from "next/server";

import { policyRecommendations } from "@/lib/adjudicate/policy";
import { recommendationsFor } from "@/lib/adjudicate/store";
import { BffFailure, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/**
 * How many reviews one lookup may ask about.
 *
 * The inbox pages well under this; the bound exists so a hand-built URL cannot
 * turn one request into an unbounded `IN (…)` against the control plane.
 */
const MAX_IDS = 200;

/**
 * The stored recommendations for a page of reviews, keyed by review id (V6).
 *
 * A batch read rather than one call per row: the inbox renders a page at a
 * time, and a request per row would be a storm against the control-plane
 * Postgres for data that is decorative until a steward looks at it.
 *
 * Viewer, unlike the POST that creates one. Reading what the model already said
 * costs nothing and spends no tokens — and a viewer who can see the pair and
 * its score is not learning anything new from an opinion about it.
 *
 * Two sources, merged (#1613): what a person asked the model for, in the
 * BFF-owned `review_recommendations`, and what the dataset's review policy had
 * the model say about the pairs it left for people, which er-server holds. A
 * person's request wins where both exist — it is the newer question.
 *
 * Note this static segment SHADOWS the sibling `[reviewId]` route, which is
 * Next.js's documented precedence and is safe here only because review ids are
 * ULIDs — a review could never be called `recommendations`. Worth knowing
 * before adding another static child beside a dynamic one.
 */
export async function GET(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const ids = new URL(request.url).searchParams.getAll("review_id").filter((id) => id !== "");
    if (ids.length > MAX_IDS) {
      throw new BffFailure(
        422,
        "validation",
        `at most ${String(MAX_IDS)} review_id values per request`,
      );
    }
    // De-duplicated so a repeated id cannot inflate the query, and because the
    // response is keyed by id anyway — duplicates could never be distinguished.
    // "default": the one dataset every org has until the dataset-scoped routes
    // land and this route moves under datasets/[ds].
    const unique = [...new Set(ids)];
    const asked = await recommendationsFor(org, ds, unique);
    const missing = unique.filter((id) => !(id in asked));
    const fromPolicy = await policyRecommendations(access, missing);
    return NextResponse.json({ ...fromPolicy, ...asked });
  });
}
