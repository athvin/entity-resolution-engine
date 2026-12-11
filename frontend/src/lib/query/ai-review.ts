"use client";

import { useInfiniteQuery, useMutation, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { queryKeys } from "./keys";

/** One decision the model made under the dataset's review policy (#1613). */
export interface AiDecision {
  id: string;
  review_id: string;
  rec_a_key: string;
  rec_b_key: string;
  match_probability: number | null;
  outcome: "decided" | "left" | "abstained";
  verdict: string | null;
  confidence: number | null;
  reasoning: string | null;
  model: string;
  resolution: string | null;
  decided_by: string | null;
  overridden_by: string | null;
  overridden_at: string | null;
  created_at: string;
}

interface AiDecisionPage {
  items: AiDecision[];
  next_cursor: string | null;
}

/** The dataset's AI decisions, newest first, a page at a time. */
export function useAiDecisions(org: string, ds: string) {
  return useInfiniteQuery({
    queryKey: queryKeys.aiDecisions(org, ds),
    queryFn: ({ pageParam }) => {
      const params = new URLSearchParams({ outcome: "decided", limit: "50" });
      if (pageParam) params.set("cursor", pageParam);
      return bffFetch(`/api/orgs/${org}/datasets/${ds}/ai-adjudications?${params.toString()}`);
    },
    initialPageParam: "",
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  });
}

/**
 * Undo one AI decision: the pair goes back in the queue (or the entity it
 * merged splits), and who undid it is recorded. The queue and the decision
 * list both change, so both are refetched.
 */
export function useUndoAiDecision(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (reviewId: string) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/reviews/${encodeURIComponent(reviewId)}/undo-ai`, {
        method: "POST",
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.aiDecisions(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.reviews(org, ds) });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_0d9a3e52b61cd7c8: [`/api/orgs/${string}/datasets/${string}/ai-adjudications`, AiDecisionPage];
    r_0370640800101711: [
      `post /api/orgs/${string}/datasets/${string}/reviews/${string}/undo-ai`,
      { status: string; action_ids: string[]; apply_job: string },
    ];
  }
}
