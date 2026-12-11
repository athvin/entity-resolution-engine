import "server-only";

import type { AiResolved } from "@/lib/ai/resolve";
import { BffFailure, forward, type EffectiveOrgAccess } from "@/lib/bff/proxy";
import { saveRecommendation, type StoredRecommendation } from "./store";
import type { Verdict } from "./verdicts";

/** er-server's answer about one pair (`POST …/reviews/{id}/recommend`, #1618). */
interface ServerRecommendation {
  verdict: Verdict | null;
  confidence: number | null;
  reasoning: string | null;
  /** Why there is no verdict; an abstention is never a verdict. */
  abstention: string | null;
  match_probability: number | null;
  model: string;
}

/**
 * Adjudicate ONE review pair and store the result.
 *
 * Shared by the single-review route and the bulk one so there is exactly one
 * implementation of "what the model is asked and what is done with the answer".
 * Two copies would drift, and the half that drifted would be the bulk path —
 * the one nobody watches a single response from.
 *
 * **The model call is er-server's** (#1716): `POST …/recommend` reads the pair,
 * asks the model through `er-ai` with the same prompt the unattended review
 * uses, and meters the call there, so there is one prompt and one meter. This
 * app keeps what is its own: the stored recommendation the inbox shows, and an
 * org's own sealed model key, handed over for the request (`aiKey`).
 *
 * Throws `BffFailure` for every refusal, so the single route can surface it
 * directly while the bulk route catches it per item and keeps going.
 */
export async function adjudicateReview(
  access: EffectiveOrgAccess,
  org: string,
  ds: string,
  reviewId: string,
  ai: AiResolved,
): Promise<StoredRecommendation> {
  const answer = await forward(
    access,
    `/v1/orgs/${org}/datasets/${ds}/reviews/${encodeURIComponent(reviewId)}/recommend`,
    {
      method: "POST",
      role: "steward",
      aiKey: ai.keySource === "org" ? ai.apiKey : undefined,
    },
  );
  if (answer.verdict === null || answer.confidence === null || answer.reasoning === null) {
    // Includes the safety-refusal case: an abstention is "no recommendation",
    // which the caller shows as such rather than as an outage.
    throw new BffFailure(502, "internal", "the model did not return a usable recommendation");
  }
  return saveRecommendation(
    org,
    ds,
    reviewId,
    { verdict: answer.verdict, confidence: answer.confidence, reasoning: answer.reasoning },
    {
      model: answer.model,
      matchProbability: answer.match_probability,
      requestedBy: access.identity.user.email,
    },
  );
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    review_recommendation: [
      `post /v1/orgs/${string}/datasets/${string}/reviews/${string}/recommend`,
      ServerRecommendation,
    ];
  }
}
