import "server-only";

import { forward, type EffectiveDatasetAccess } from "@/lib/bff/proxy";
import type { StoredRecommendation } from "./store";

/** One judgement as er-server returns it (`GET …/ai-adjudications`). */
export interface AiJudgement {
  id: string;
  review_id: string;
  rec_a_key: string;
  rec_b_key: string;
  match_probability: number | null;
  outcome: "decided" | "left" | "abstained";
  verdict: string | null;
  confidence: number | null;
  reasoning: string | null;
  abstention: string | null;
  model: string;
  resolution: string | null;
  decided_by: string | null;
  overridden_by: string | null;
  overridden_at: string | null;
  run_id: string | null;
  job_id: string;
  created_at: string;
}

/** Who a recommendation the dataset's policy asked for is attributed to. */
export const POLICY_REQUESTER = "the dataset's review policy";

/**
 * What the model said about the pairs it LEFT in the queue (#1613), shaped as
 * the recommendations the inbox already shows.
 *
 * A dataset whose policy recommends, or decides only above a confidence, has
 * the model's answer on pairs no person asked about. Those answers live in
 * er-server (`ai_adjudications`), not in `erweb.review_recommendations`, so
 * the queue reads both: an answer a person asked for wins, because it is the
 * newer question. An abstention is not a recommendation and is left out.
 *
 * Decorative, so a failure here returns nothing rather than failing the
 * inbox — the pair still shows, without an opinion beside it.
 */
export async function policyRecommendations(
  access: EffectiveDatasetAccess,
  reviewIds: string[],
): Promise<Record<string, StoredRecommendation>> {
  if (reviewIds.length === 0) return {};
  const searchParams = new URLSearchParams({ outcome: "left", limit: "500" });
  for (const id of reviewIds) searchParams.append("review_id", id);
  let page: { items: AiJudgement[] };
  try {
    page = await forward(
      access,
      `/v1/orgs/${access.org}/datasets/${access.dataset}/ai-adjudications`,
      { searchParams },
    );
  } catch {
    return {};
  }
  const out: Record<string, StoredRecommendation> = {};
  for (const item of page.items) {
    if (item.verdict === null || item.confidence === null || item.reasoning === null) continue;
    out[item.review_id] = {
      review_id: item.review_id,
      verdict: item.verdict,
      confidence: item.confidence,
      reasoning: item.reasoning,
      model: item.model,
      match_probability: item.match_probability,
      requested_by: POLICY_REQUESTER,
      created_at: item.created_at,
    };
  }
  return out;
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    policy_judgements: [
      `/v1/orgs/${string}/datasets/${string}/ai-adjudications`,
      { items: AiJudgement[] },
    ];
  }
}
