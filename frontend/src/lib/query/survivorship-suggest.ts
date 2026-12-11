import { useMutation } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { AiStatus } from "@/lib/query/source-analysis";

/** One golden attribute's suggested chain. */
export interface SurvivorshipRuleSuggestion {
  attribute: string;
  /** As configured, without the terminal `record_key ASC`. */
  current: string[];
  /** In the config's own words; the loader appends the terminal tiebreak. */
  suggested: string[];
  /** 0–1. */
  confidence: number;
  reason: string;
  basis: "profile" | "model";
}

export interface SurvivorshipRank {
  source: string;
  /** The suggested `priority_rank`; 1 is most trusted. */
  rank: number;
  current_rank: number | null;
}

export interface SurvivorshipTrustSuggestion {
  order: SurvivorshipRank[];
  reason: string;
  basis: "profile" | "model";
}

/** `POST …/survivorship/suggest` (#1617): a suggestion, never applied. */
export interface SurvivorshipSuggestion {
  snapshot: number;
  ai_status: AiStatus;
  ai_detail: string | null;
  model: string | null;
  /** Only the attributes worth changing. */
  rules: SurvivorshipRuleSuggestion[];
  /** Null when the trust order should stay as it is. */
  trust: SurvivorshipTrustSuggestion | null;
}

/** Ask for a suggestion over a draft. A mutation, not a query: it may spend a
 * model call, so it runs when a person asks and never on a refetch. */
export function useSurvivorshipSuggestion(org: string, ds: string) {
  return useMutation({
    mutationFn: (yaml: string | null) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/survivorship/suggest`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(yaml === null ? {} : { yaml }),
      }),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_aa6f3bc52baf8cc2: [
      `post /api/orgs/${string}/datasets/${string}/survivorship/suggest`,
      SurvivorshipSuggestion,
    ];
  }
}
