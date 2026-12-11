"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { queryKeys } from "./keys";

/** One stored recommendation, mirroring the BFF's `StoredRecommendation`. */
export interface ReviewRecommendation {
  review_id: string;
  verdict: string;
  confidence: number;
  reasoning: string;
  model: string;
  match_probability: number | null;
  requested_by: string;
  created_at: string;
}

/**
 * The recommendations for a page of reviews, keyed by review id.
 *
 * One request for the whole page rather than one per row — the inbox renders a
 * page at a time and a request per row would be a storm for data that is
 * decorative until someone looks at it.
 *
 * The key includes the sorted id list so a different page is a different cache
 * entry; sorted because the inbox's order is not stable across refetches and an
 * order-sensitive key would miss a cache it should have hit.
 */
export function useReviewRecommendations(org: string, ds: string, reviewIds: string[]) {
  const ids = [...new Set(reviewIds)].sort();
  return useQuery({
    queryKey: queryKeys.reviewRecommendations(org, ds, ids),
    queryFn: () => {
      const params = new URLSearchParams();
      for (const id of ids) params.append("review_id", id);
      return bffFetch(
        `/api/orgs/${org}/datasets/${ds}/reviews/recommendations?${params.toString()}`,
      );
    },
    enabled: ids.length > 0,
  });
}

/** One pair's outcome in a bulk run. */
export interface BulkOutcome {
  review_id: string;
  ok: boolean;
  verdict?: string;
  error?: string;
}

export interface BulkAdjudicateResult {
  outcomes: BulkOutcome[];
  answered: number;
  asked: number;
}

/**
 * Adjudicate several pairs at once.
 *
 * Always resolves on a 200 — the route reports per-item outcomes rather than a
 * status for the batch, because "7 of 10 answered" has no HTTP status. The
 * caller reads `answered`/`asked` to say what happened.
 */
export function useRecommendBulk(org: string, ds: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (reviewIds: string[]) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/reviews/recommend-bulk`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ review_ids: reviewIds }),
      }),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: queryKeys.reviewRecommendationsAll(org, ds) });
    },
  });
}

export function useRecommendReview(org: string, ds: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (reviewId: string) =>
      bffFetch(
        `/api/orgs/${org}/datasets/${ds}/reviews/${encodeURIComponent(reviewId)}/recommend`,
        { method: "POST" },
      ),
    // Invalidate the whole family rather than patching one cache entry: the key
    // carries the page's id list, so the entry this row belongs to is not
    // knowable from the row alone.
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: queryKeys.reviewRecommendationsAll(org, ds) });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_8a3664e910b74701: [
      `/api/orgs/${string}/datasets/${string}/reviews/recommendations`,
      Record<string, ReviewRecommendation>,
    ];
    r_2bc4f72cb273ccf7: [
      `post /api/orgs/${string}/datasets/${string}/reviews/recommend-bulk`,
      BulkAdjudicateResult,
    ];
    r_4feec6dcb9cede9e: [
      `post /api/orgs/${string}/datasets/${string}/reviews/${string}/recommend`,
      ReviewRecommendation,
    ];
  }
}
